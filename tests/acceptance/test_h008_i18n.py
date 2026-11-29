"""Testes de aceitacao da historia H-008 (RF-08, RNF-06, RNF-04, RNF-05)."""

from __future__ import annotations

import ast
import json
import string
import time
import tkinter as tk
from pathlib import Path
from tkinter import ttk
from typing import cast

import pytest

from litegif.app import create_app_context
from litegif.core.errors import LiteGifError
from litegif.core.i18n import (
    FALLBACK_LANGUAGE,
    SUPPORTED_LANGUAGES,
    locales_directory,
)
from litegif.core.settings import AppSettings, SettingsStore
from litegif.ui.main_window import MainWindow


def _placeholders(template: str) -> set[str]:
    names: set[str] = set()
    for _, field_name, _, _ in string.Formatter().parse(template):
        if field_name is not None:
            assert field_name.strip(), f"Placeholder vazio em: {template!r}"
            names.add(field_name)
    return names


def _collect_source_keys(src_root: Path) -> set[str]:
    keys: set[str] = set()
    methods = {"t", "set_status", "show_error"}
    for py_file in src_root.rglob("*.py"):
        tree = ast.parse(py_file.read_text(encoding="utf-8"), filename=str(py_file))
        for node in ast.walk(tree):
            if not isinstance(node, ast.Call) or not node.args:
                continue
            first = node.args[0]
            if not isinstance(first, ast.Constant) or not isinstance(first.value, str):
                continue
            if isinstance(node.func, ast.Attribute) and node.func.attr in methods:
                keys.add(first.value)
            elif isinstance(node.func, ast.Name) and node.func.id == "LiteGifError":
                keys.add(first.value)
    return keys


def _new_window_host(tk_root: tk.Tk) -> tk.Tk:
    host = tk.Toplevel(tk_root)
    host.withdraw()
    return cast(tk.Tk, host)


class _SampleChildView:
    """View filha simulando botoes e rotulos traduziveis de captura/editor."""

    def __init__(self, parent: ttk.Frame, window: MainWindow) -> None:
        self._window = window
        self.frame = ttk.Frame(parent)
        self.mode_lbl = ttk.Label(self.frame)
        self.record_btn = ttk.Button(self.frame)
        self.save_btn = ttk.Button(self.frame)
        self.frame.pack()
        self.mode_lbl.pack()
        self.record_btn.pack()
        self.save_btn.pack()

    def retranslate(self) -> None:
        i18n = self._window.i18n
        self.mode_lbl.configure(text=i18n.t("capture.mode.title"))
        self.record_btn.configure(text=i18n.t("capture.action.record"))
        self.save_btn.configure(text=i18n.t("editor.action.save_gif"))


def test_ct_h008_01_first_launch_portuguese_system(
    isolated_config_dir: Path,
    tk_root: tk.Tk,
) -> None:
    """CT-H-008-01: primeira abertura em SO portugues carrega toda a UI em pt-BR."""
    assert not (isolated_config_dir / "config.json").exists()
    pt_locales = (
        "pt_BR",
        "pt-BR",
        "pt-PT",
        "pt",
        "pt_BR.UTF-8",
        "pt_BR@euro",
        "Portuguese_Brazil",
    )
    for system_locale in pt_locales:
        ctx = create_app_context(isolated_config_dir, system_locale=system_locale)
        assert ctx.i18n.language == "pt-BR"
        assert ctx.i18n.t("status.ready") == "Pronto para gravar"

    host = _new_window_host(tk_root)
    try:
        ctx_ui = create_app_context(isolated_config_dir, system_locale="pt_BR")
        window = MainWindow(
            root=host,
            i18n=ctx_ui.i18n,
            settings_store=ctx_ui.settings_store,
            settings=ctx_ui.settings,
        )
        assert ctx_ui.i18n.language == "pt-BR"
        assert window._lang_lbl.cget("text") == "Idioma"
        assert window._lang_var.get() == "Português (Brasil)"
        assert window._status_lbl.cget("text") == "Pronto para gravar"
        assert window._error_close_btn.cget("text") == "Fechar"
        assert "100% offline" in window._subtitle_lbl.cget("text")
    finally:
        host.destroy()


def test_ct_h008_02_first_launch_other_languages_fallback_en(
    isolated_config_dir: Path,
    tk_root: tk.Tk,
) -> None:
    """CT-H-008-02: primeira abertura em outros idiomas usa fallback Ingles."""
    other_locales = ("en_US", "en-GB", "fr_FR", "de_DE", "es_ES", "ja_JP", "C", "POSIX", "")
    for system_locale in other_locales:
        ctx = create_app_context(isolated_config_dir, system_locale=system_locale)
        assert ctx.i18n.language == FALLBACK_LANGUAGE
        assert ctx.i18n.t("status.ready") == "Ready to record"

    host = _new_window_host(tk_root)
    try:
        ctx_ui = create_app_context(isolated_config_dir, system_locale="fr_FR")
        window = MainWindow(
            root=host,
            i18n=ctx_ui.i18n,
            settings_store=ctx_ui.settings_store,
            settings=ctx_ui.settings,
        )
        assert ctx_ui.i18n.language == FALLBACK_LANGUAGE
        assert window._lang_lbl.cget("text") == "Language"
        assert window._lang_var.get() == "English"
        assert window._status_lbl.cget("text") == "Ready to record"
        assert window._error_close_btn.cget("text") == "Close"
    finally:
        host.destroy()


def test_ct_h008_03_immediate_ui_language_switch_without_restart(
    isolated_config_dir: Path,
    tk_root: tk.Tk,
) -> None:
    """CT-H-008-03: troca no seletor atualiza todos os elementos imediatamente sem reiniciar."""
    host = _new_window_host(tk_root)
    try:
        ctx = create_app_context(isolated_config_dir, system_locale="pt_BR")
        window = MainWindow(
            root=host,
            i18n=ctx.i18n,
            settings_store=ctx.settings_store,
            settings=ctx.settings,
        )
        child = _SampleChildView(window.content_frame, window)
        window.register_view(child)
        window.show_error(LiteGifError("error.area.too_small", min_px=16))

        assert window._lang_lbl.cget("text") == "Idioma"
        assert window._error_close_btn.cget("text") == "Fechar"
        assert "16x16" in window._error_lbl.cget("text")
        assert "Selecione uma área" in window._error_lbl.cget("text")
        assert child.mode_lbl.cget("text") == "Modo de captura"
        assert child.record_btn.cget("text") == "Gravar"
        assert child.save_btn.cget("text") == "Salvar GIF"

        # Alterna para English via evento real do Combobox (sem reiniciar janela).
        window._lang_var.set("English")
        window._lang_combo.event_generate("<<ComboboxSelected>>")
        host.update()

        assert ctx.i18n.language == "en"
        assert window._lang_lbl.cget("text") == "Language"
        assert window._status_lbl.cget("text") == "Ready to record"
        assert window._error_close_btn.cget("text") == "Close"
        assert window._error_lbl.cget("text") == "Please select an area of at least 16x16 pixels."
        assert child.mode_lbl.cget("text") == "Capture mode"
        assert child.record_btn.cget("text") == "Record"
        assert child.save_btn.cget("text") == "Save GIF"

        # Alterna de volta para Portugues (Brasil) imediatamente.
        window._lang_var.set("Português (Brasil)")
        window._lang_combo.event_generate("<<ComboboxSelected>>")
        host.update()

        assert ctx.i18n.language == "pt-BR"
        assert window._lang_lbl.cget("text") == "Idioma"
        assert window._status_lbl.cget("text") == "Pronto para gravar"
        assert window._error_close_btn.cget("text") == "Fechar"
        assert (
            window._error_lbl.cget("text")
            == "Selecione uma área de pelo menos 16x16 pixels."
        )
        assert child.record_btn.cget("text") == "Gravar"
        assert child.save_btn.cget("text") == "Salvar GIF"
    finally:
        host.destroy()


def test_ct_h008_04_manual_selection_persists_across_restarts(
    isolated_config_dir: Path,
    tk_root: tk.Tk,
) -> None:
    """CT-H-008-04: idioma escolhido manualmente permanece ativo apos fechar e reabrir."""
    # Sessao 1: SO em portugues, usuario troca manualmente para English.
    host1 = _new_window_host(tk_root)
    try:
        ctx1 = create_app_context(isolated_config_dir, system_locale="pt_BR")
        win1 = MainWindow(
            root=host1,
            i18n=ctx1.i18n,
            settings_store=ctx1.settings_store,
            settings=ctx1.settings,
        )
        win1._lang_var.set("English")
        win1._lang_combo.event_generate("<<ComboboxSelected>>")
        host1.update()
        assert SettingsStore(isolated_config_dir).load().language == "en"
    finally:
        host1.destroy()

    # Sessao 2: reabre com SO em portugues -> preferencia "en" prevalece.
    host2 = _new_window_host(tk_root)
    try:
        ctx2 = create_app_context(isolated_config_dir, system_locale="pt_BR")
        win2 = MainWindow(
            root=host2,
            i18n=ctx2.i18n,
            settings_store=ctx2.settings_store,
            settings=ctx2.settings,
        )
        assert ctx2.i18n.language == "en"
        assert win2._lang_var.get() == "English"
        assert win2._lang_lbl.cget("text") == "Language"

        # Troca manualmente para pt-BR.
        win2.select_language("Português (Brasil)")
    finally:
        host2.destroy()

    # Sessao 3: reabre com SO em ingles -> preferencia "pt-BR" prevalece.
    host3 = _new_window_host(tk_root)
    try:
        ctx3 = create_app_context(isolated_config_dir, system_locale="en_US")
        win3 = MainWindow(
            root=host3,
            i18n=ctx3.i18n,
            settings_store=ctx3.settings_store,
            settings=ctx3.settings,
        )
        assert ctx3.i18n.language == "pt-BR"
        assert win3._lang_var.get() == "Português (Brasil)"
        assert win3._lang_lbl.cget("text") == "Idioma"
    finally:
        host3.destroy()


@pytest.mark.parametrize("invalid_lang", ["es", "fr-FR", "pt-br", "EN", "", "   "])
def test_ct_h008_05_rejects_invalid_locale(
    isolated_config_dir: Path,
    invalid_lang: str,
) -> None:
    """CT-H-008-05: locale nao suportado e rejeitado sem corromper estado ou config."""
    ctx = create_app_context(isolated_config_dir, system_locale="pt_BR")
    notified: list[str] = []
    ctx.i18n.subscribe(notified.append)

    with pytest.raises(ValueError, match="Idioma nao suportado"):
        ctx.i18n.set_language(invalid_lang)

    assert ctx.i18n.language == "pt-BR"
    assert notified == []
    assert not (isolated_config_dir / "config.json").exists()


@pytest.mark.parametrize(
    ("raw_content", "system_locale", "expected"),
    [
        (None, "pt_BR", "pt-BR"),
        (None, "de_DE", "en"),
        ("{json quebrado", "pt_BR", "pt-BR"),
        ("{json quebrado", "ja_JP", "en"),
        ("[1, 2, 3]", "pt_BR", "pt-BR"),
        ("null", "fr_FR", "en"),
        ('{"language": "es-ES"}', "pt_BR", "pt-BR"),
        ('{"language": "es-ES"}', "en_US", "en"),
        ('{"language": 123}', "pt_BR", "pt-BR"),
        ('{"language": ""}', "fr_FR", "en"),
    ],
)
def test_ct_h008_06_corrupted_or_missing_config_falls_back_safely(
    tmp_path: Path,
    raw_content: str | None,
    system_locale: str,
    expected: str,
) -> None:
    """CT-H-008-06: config ausente, JSON invalido ou idioma salvo invalido nao derruba o app."""
    cfg_dir = tmp_path / "cfg"
    if raw_content is not None:
        cfg_dir.mkdir(parents=True, exist_ok=True)
        (cfg_dir / "config.json").write_text(raw_content, encoding="utf-8")

    ctx = create_app_context(cfg_dir, system_locale=system_locale)
    assert ctx.i18n.language == expected


def test_ct_h008_07_write_permission_error_keeps_ui_responsive(
    isolated_config_dir: Path,
    monkeypatch: pytest.MonkeyPatch,
    tk_root: tk.Tk,
) -> None:
    """CT-H-008-07: erro de escrita ao salvar preferencia nao fecha o app e traduz erros."""
    host = _new_window_host(tk_root)
    try:
        ctx = create_app_context(isolated_config_dir, system_locale="pt_BR")

        def _deny_write(_settings: AppSettings) -> None:
            raise PermissionError("Acesso negado ao disco")

        monkeypatch.setattr(ctx.settings_store, "save", _deny_write)

        window = MainWindow(
            root=host,
            i18n=ctx.i18n,
            settings_store=ctx.settings_store,
            settings=ctx.settings,
        )
        window.show_error(LiteGifError("error.save.failed", reason="Permissão negada"))
        assert "Não foi possível salvar" in window._error_lbl.cget("text")

        window.select_language("English")
        host.update()

        assert ctx.i18n.language == "en"
        assert window._lang_lbl.cget("text") == "Language"
        assert window._error_lbl.cget("text") == "Could not save the GIF file: Permissão negada"
    finally:
        host.destroy()


def test_ct_h008_08_limits_special_chars_and_destroy_cleanup(
    isolated_config_dir: Path,
    tk_root: tk.Tk,
) -> None:
    """CT-H-008-08: chave ausente, parametro invalido, acentos e limpeza no <Destroy>."""
    host = _new_window_host(tk_root)
    ctx = create_app_context(isolated_config_dir, system_locale="pt_BR")
    try:
        window = MainWindow(
            root=host,
            i18n=ctx.i18n,
            settings_store=ctx.settings_store,
            settings=ctx.settings,
        )
        assert ctx.i18n.t("chave.inexistente.teste") == "chave.inexistente.teste"
        assert "{min_px}" in ctx.i18n.t("error.area.too_small", errado=10)

        special_reason = "Caminho inválido: ação/ção (100%) #1"
        window.show_error(LiteGifError("error.save.failed", reason=special_reason))
        assert special_reason in window._error_lbl.cget("text")

        window.select_language("English")
        host.update()
        assert window._error_lbl.cget("text") == f"Could not save the GIF file: {special_reason}"
    finally:
        host.destroy()

    # Apos destruir a janela, atualizar idioma no servico nao dispara TclError.
    ctx.i18n.set_language("pt-BR", persist=False)
    assert ctx.i18n.language == "pt-BR"


def test_ct_h008_09_rnf06_full_i18n_parity_and_references() -> None:
    """CT-H-008-09 (RNF-06): 100% de paridade pt-BR/en, sem vazios e todas chaves usadas."""
    loc_dir = locales_directory()
    catalogs: dict[str, dict[str, str]] = {}
    for lang in SUPPORTED_LANGUAGES:
        path = loc_dir / f"{lang}.json"
        assert path.exists(), f"Catalogo ausente: {path}"
        data = json.loads(path.read_text(encoding="utf-8"))
        assert isinstance(data, dict) and data
        catalogs[lang] = data

    pt_br = catalogs["pt-BR"]
    en = catalogs["en"]
    assert set(pt_br.keys()) == set(en.keys())

    for key in pt_br:
        assert isinstance(pt_br[key], str) and pt_br[key].strip(), f"Texto vazio pt-BR: {key}"
        assert isinstance(en[key], str) and en[key].strip(), f"Texto vazio en: {key}"
        assert _placeholders(pt_br[key]) == _placeholders(en[key]), (
            f"Placeholders divergentes na chave {key}"
        )

    src_root = Path(__file__).resolve().parents[2] / "src" / "litegif"
    referenced = _collect_source_keys(src_root)
    assert referenced
    assert not (referenced - set(pt_br.keys()))
    assert not (referenced - set(en.keys()))


def test_ct_h008_10_rnf04_fast_offline_startup(
    isolated_config_dir: Path,
    tk_root: tk.Tk,
) -> None:
    """CT-H-008-10 (RNF-02/RNF-04): abertura offline da janela inicial em <= 3 segundos."""
    t0 = time.perf_counter()
    host = _new_window_host(tk_root)
    try:
        ctx = create_app_context(isolated_config_dir, system_locale="pt_BR")
        window = MainWindow(
            root=host,
            i18n=ctx.i18n,
            settings_store=ctx.settings_store,
            settings=ctx.settings,
        )
        host.update_idletasks()
        elapsed = time.perf_counter() - t0
        assert window._title_lbl.cget("text") == "LiteGif"
        assert elapsed <= 3.0, f"Abertura excedeu 3s: {elapsed:.2f}s"
    finally:
        host.destroy()


@pytest.mark.parametrize(
    "raw_payload",
    [
        b"\xff\xfe",
        b'{"schema_version": "abc", "language": "en"}',
        b'{"schema_version": null, "language": "en"}',
        b'{"schema_version": true, "language": "en"}',
    ],
)
def test_ct_b001_corrupted_utf8_and_schema_version_startup_and_recovery(
    tmp_path: Path,
    tk_root: tk.Tk,
    raw_payload: bytes,
) -> None:
    """CT-B-001-01 (B-001): config.json invalido abre no padrao e recupera ao salvar."""
    cfg_dir = tmp_path / "cfg"
    cfg_dir.mkdir(parents=True, exist_ok=True)
    cfg_file = cfg_dir / "config.json"
    cfg_file.write_bytes(raw_payload)

    host = _new_window_host(tk_root)
    try:
        ctx = create_app_context(cfg_dir, system_locale="pt_BR")
        window = MainWindow(
            root=host,
            i18n=ctx.i18n,
            settings_store=ctx.settings_store,
            settings=ctx.settings,
        )
        host.update_idletasks()
        assert ctx.i18n.language == "pt-BR"
        assert window._title_lbl.cget("text") == "LiteGif"

        # Trocar idioma sobrescreve o config.json corrompido com JSON valido persistido.
        window.select_language("English")
        saved = json.loads(cfg_file.read_text(encoding="utf-8"))
        assert saved["schema_version"] == 1
        assert saved["language"] == "en"
    finally:
        if host.winfo_exists():
            host.destroy()
