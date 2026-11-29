"""Testes unitarios de AnnotationStore e validacoes (H-005 T1)."""

from __future__ import annotations

import pytest

from litegif.core.annotations import (
    AnnotationKind,
    AnnotationStore,
    validate_annotation_text,
    validate_hex_color,
    validate_time_range,
)
from litegif.core.errors import LiteGifError


def test_add_move_resize_update_and_remove_annotations() -> None:
    store = AnnotationStore()
    rect = store.add(
        AnnotationKind.RECT,
        x=10,
        y=20,
        x2=110,
        y2=80,
        color="#ef4444",
        full_gif=True,
    )
    arrow = store.add(
        AnnotationKind.ARROW,
        x=20,
        y=30,
        x2=120,
        y2=90,
        color="#2563EB",
        full_gif=False,
        start_ms=200,
        end_ms=800,
    )
    text_ann = store.add(
        AnnotationKind.TEXT,
        x=40,
        y=50,
        x2=160,
        y2=80,
        text="  Clique aqui  ",
        color="#ffffff",
    )

    assert store.count == 3
    assert text_ann.text == "Clique aqui"
    assert arrow.color == "#2563eb"

    # Intervalo de visibilidade
    assert [a.id for a in store.active_at(100)] == [rect.id, text_ann.id]
    assert [a.id for a in store.active_at(200)] == [rect.id, arrow.id, text_ann.id]
    assert [a.id for a in store.active_at(800)] == [rect.id, arrow.id, text_ann.id]
    assert [a.id for a in store.active_at(900)] == [rect.id, text_ann.id]

    # Mover e redimensionar
    moved = store.move(rect.id, 15, -10, frame_width=200, frame_height=150)
    assert (moved.x, moved.y, moved.x2, moved.y2) == (25, 10, 125, 70)

    resized = store.resize(rect.id, x=25, y=10, x2=180, y2=120)
    assert (resized.x2, resized.y2) == (180, 120)

    # Trocar cor e intervalo
    recolored = store.update(rect.id, color="#22c55e", full_gif=False, start_ms=300, end_ms=600)
    assert recolored.color == "#22c55e"
    assert recolored.full_gif is False
    assert recolored.is_visible_at(400) is True
    assert recolored.is_visible_at(700) is False

    # Remover anotacao
    assert store.remove(arrow.id) is True
    assert store.remove(arrow.id) is False
    assert store.get(arrow.id) is None
    assert store.count == 2


@pytest.mark.parametrize("blank", ["", "   ", "\t\n"])
def test_empty_text_annotation_is_rejected_on_add_and_update(blank: str) -> None:
    store = AnnotationStore()
    with pytest.raises(LiteGifError) as exc_add:
        store.add(AnnotationKind.TEXT, x=10, y=10, x2=100, y2=40, text=blank)
    assert exc_add.value.code == "error.annotation.empty_text"
    assert store.count == 0

    valid = store.add(AnnotationKind.TEXT, x=10, y=10, x2=100, y2=40, text="Passo 1")
    with pytest.raises(LiteGifError) as exc_upd:
        store.update(valid.id, text=blank)
    assert exc_upd.value.code == "error.annotation.empty_text"
    assert store.get(valid.id) == valid


def test_validation_helpers_reject_invalid_color_and_time_range() -> None:
    assert validate_annotation_text(" Ok ") == "Ok"
    assert validate_hex_color("#AABBCC") == "#aabbcc"
    assert validate_time_range(100, 500, max_duration_ms=400) == (100, 400)

    with pytest.raises(LiteGifError) as exc_color:
        validate_hex_color("red")
    assert exc_color.value.code == "error.annotation.invalid_color"

    with pytest.raises(LiteGifError) as exc_range:
        validate_time_range(500, 200)
    assert exc_range.value.code == "error.annotation.invalid_range"

    with pytest.raises(LiteGifError) as exc_neg:
        validate_time_range(-10, 100)
    assert exc_neg.value.code == "error.annotation.invalid_range"


def test_editor_view_annotations_canvas_properties_empty_text_and_retranslate(
    tk_root: object,
    isolated_config_dir: object,
    tmp_path: object,
) -> None:
    import tkinter as tk
    from pathlib import Path
    from typing import cast

    from PIL import Image

    from litegif.app import create_app_context
    from litegif.core.capture import CaptureTargetService
    from litegif.core.models import Region
    from litegif.core.session import SESSION_DIR_PREFIX
    from litegif.platform.contracts import MonitorInfo, PermissionStatus, WindowInfo
    from litegif.ui.main_window import MainWindow

    class _StubCap:
        def list_monitors(self) -> list[MonitorInfo]:
            return [MonitorInfo(1, "Monitor 1", Region(0, 0, 800, 600), is_primary=True)]

        def grab(self, region: Region) -> Image.Image:
            return Image.new("RGB", (region.width, region.height))

    class _StubWin:
        def list_windows(self) -> list[WindowInfo]:
            return []

    class _StubPerm:
        def check_screen_recording(self) -> PermissionStatus:
            return PermissionStatus(granted=True, message_key="")

    cfg_dir = cast(Path, isolated_config_dir)
    temp_dir = cast(Path, tmp_path) / "sessions"
    temp_dir.mkdir()
    ctx = create_app_context(cfg_dir, system_locale="pt_BR", temp_dir=temp_dir)
    service = CaptureTargetService(
        screen_capturer=_StubCap(),
        window_provider=_StubWin(),
        permission_checker=_StubPerm(),
    )
    host = cast(tk.Tk, tk.Toplevel(cast(tk.Tk, tk_root)))
    host.withdraw()
    window = MainWindow(
        root=host,
        i18n=ctx.i18n,
        settings_store=ctx.settings_store,
        settings=ctx.settings,
        capture_service=service,
        session_manager=ctx.session_manager,
    )
    try:
        session = window.session_manager.create_session(width=200, height=120)
        for idx in range(5):
            img = Image.new("RGB", (200, 120), color=(40, 60, 80))
            try:
                window.session_manager.add_frame(
                    session, img, timestamp_ms=idx * 250, duration_ms=250
                )
            finally:
                img.close()
        window.session_manager.save_manifest(session)

        window.open_editor_for_session(session)
        host.update()
        ev = window.editor_view

        # CA-4: tentar adicionar texto vazio nao cria anotacao e exibe orientacao clara
        ev._ann_text_var.set("   ")
        assert ev.add_text_annotation() is None
        assert ev.annotation_store.count == 0
        assert "ao menos um caractere" in window._error_lbl.cget("text")

        # CA-1: adicionar texto, seta e retangulo, mover, redimensionar e trocar cor
        ev._ann_text_var.set("Passo 1")
        text_ann = ev.add_text_annotation()
        assert text_ann is not None
        assert window._error_lbl.cget("text") == ""
        assert ev.selected_annotation_id == text_ann.id

        rect_ann = ev.add_rect_annotation()
        assert rect_ann is not None
        arrow_ann = ev.add_arrow_annotation()
        assert arrow_ann is not None
        assert ev.annotation_store.count == 3

        # Mover e redimensionar retangulo selecionado
        ev.select_annotation(rect_ann.id)
        moved = ev.move_selected_annotation(10, 15)
        assert moved is not None
        assert moved.x == rect_ann.x + 10
        assert moved.y == rect_ann.y + 15

        resized = ev.resize_selected_annotation(
            x=moved.x, y=moved.y, x2=moved.x + 90, y2=moved.y + 50
        )
        assert resized is not None
        assert (resized.x2 - resized.x, resized.y2 - resized.y) == (90, 50)

        # Trocar cor via seletor
        ev._ann_color_var.set("Verde")
        ev._on_annotation_color_selected(None)
        updated_rect = ev.annotation_store.get(rect_ann.id)
        assert updated_rect is not None and updated_rect.color == "#22c55e"

        # CA-2: definir intervalo [0.5s, 0.8s] -> visivel em 500ms, oculta em 0ms e 1000ms
        ev._ann_full_gif_var.set(False)
        ev._on_full_gif_toggled()
        ev._ann_start_var.set("0.5")
        ev._ann_end_var.set("0.8")
        assert ev.apply_annotation_properties() is True

        assert ev.playback is not None
        ev.playback.seek_index(0)  # 0ms -> rect oculta no overlay
        ev._render_current_frame()
        assert rect_ann.id not in ev._rendered_annotation_ids

        ev.playback.seek_index(2)  # 500ms -> rect visivel no overlay
        ev._render_current_frame()
        assert rect_ann.id in ev._rendered_annotation_ids

        # CA-4 ao sair da edicao deixando texto existente vazio: nao corrompe nem cria vazio
        ev.select_annotation(text_ann.id)
        ev._ann_text_var.set("")
        assert ev.apply_annotation_properties() is False
        assert "ao menos um caractere" in window._error_lbl.cget("text")
        still_valid = ev.annotation_store.get(text_ann.id)
        assert still_valid is not None and still_valid.text == "Passo 1"

        # Retranslate PT-BR -> EN imediato
        window.select_language("English")
        host.update()
        assert ev._ann_frame.cget("text") == "Annotations"
        assert ev._add_text_btn.cget("text") == "+ Text"
        assert ev._add_arrow_btn.cget("text") == "+ Arrow"
        assert ev._add_rect_btn.cget("text") == "+ Rectangle"
        assert ev._ann_full_gif_chk.cget("text") == "Show on full GIF"
        assert ev._ann_remove_btn.cget("text") == "Remove"
        assert "at least one character" in window._error_lbl.cget("text")

        # CA-3: remover anotacao selecionada desaparece imediatamente
        ev.select_annotation(rect_ann.id)
        assert ev.remove_selected_annotation() is True
        assert ev.annotation_store.get(rect_ann.id) is None
        assert rect_ann.id not in ev._rendered_annotation_ids
    finally:
        window.close()
        import gc

        gc.collect()
    assert list(temp_dir.glob(f"{SESSION_DIR_PREFIX}*")) == []


@pytest.mark.parametrize(
    ("raw", "expected_ms"),
    [
        ("0", 0),
        ("0.5", 500),
        ("1,25", 1250),
        (" 2.5 ", 2500),
    ],
)
def test_parse_seconds_to_ms_valid(raw: str, expected_ms: int) -> None:
    from litegif.ui.editor_view import _parse_seconds_to_ms

    assert _parse_seconds_to_ms(raw) == expected_ms


@pytest.mark.parametrize(
    "invalid_raw",
    [
        "inf",
        "-inf",
        "+inf",
        "Infinity",
        "-Infinity",
        "nan",
        "NaN",
        "1e308",
        "-1e308",
        "abc",
        "",
    ],
)
def test_parse_seconds_to_ms_rejects_non_finite_and_invalid(invalid_raw: str) -> None:
    from litegif.ui.editor_view import _parse_seconds_to_ms

    with pytest.raises(ValueError):
        _parse_seconds_to_ms(invalid_raw)


def test_editor_view_rejects_non_finite_annotation_range_without_overflow(
    tk_root: object,
    isolated_config_dir: object,
    tmp_path: object,
) -> None:
    """Regressao B-007: inf/-inf/nan/overflow em Inicio/Fim exibem erro localizado."""
    import tkinter as tk
    from pathlib import Path
    from typing import cast

    from PIL import Image

    from litegif.app import create_app_context
    from litegif.core.capture import CaptureTargetService
    from litegif.core.models import Region
    from litegif.core.session import SESSION_DIR_PREFIX
    from litegif.platform.contracts import MonitorInfo, PermissionStatus, WindowInfo
    from litegif.ui.main_window import MainWindow

    class _StubCap:
        def list_monitors(self) -> list[MonitorInfo]:
            return [MonitorInfo(1, "Monitor 1", Region(0, 0, 800, 600), is_primary=True)]

        def grab(self, region: Region) -> Image.Image:
            return Image.new("RGB", (region.width, region.height))

    class _StubWin:
        def list_windows(self) -> list[WindowInfo]:
            return []

    class _StubPerm:
        def check_screen_recording(self) -> PermissionStatus:
            return PermissionStatus(granted=True, message_key="")

    cfg_dir = cast(Path, isolated_config_dir)
    temp_dir = cast(Path, tmp_path) / "sessions"
    temp_dir.mkdir()
    ctx = create_app_context(cfg_dir, system_locale="pt_BR", temp_dir=temp_dir)
    service = CaptureTargetService(
        screen_capturer=_StubCap(),
        window_provider=_StubWin(),
        permission_checker=_StubPerm(),
    )
    host = cast(tk.Tk, tk.Toplevel(cast(tk.Tk, tk_root)))
    host.withdraw()
    window = MainWindow(
        root=host,
        i18n=ctx.i18n,
        settings_store=ctx.settings_store,
        settings=ctx.settings,
        capture_service=service,
        session_manager=ctx.session_manager,
    )
    try:
        session = window.session_manager.create_session(width=160, height=90)
        for idx in range(4):
            img = Image.new("RGB", (160, 90), color=(40, 80, 120))
            try:
                window.session_manager.add_frame(
                    session, img, timestamp_ms=idx * 250, duration_ms=250
                )
            finally:
                img.close()
        window.session_manager.save_manifest(session)

        window.open_editor_for_session(session)
        host.update()
        ev = window.editor_view

        rect_ann = ev.add_rect_annotation()
        assert rect_ann is not None
        original = ev.annotation_store.get(rect_ann.id)

        cases = [
            ("inf", "1.0"),
            ("-inf", "1.0"),
            ("0.0", "inf"),
            ("0.0", "-inf"),
            ("+inf", "1.0"),
            ("Infinity", "1.0"),
            ("0.0", "-Infinity"),
            ("nan", "1.0"),
            ("0.0", "NaN"),
            ("1e308", "1.0"),
            ("0.0", "1e308"),
        ]
        for start_val, end_val in cases:
            window.clear_error()
            ev._ann_full_gif_var.set(False)
            ev._on_full_gif_toggled()
            ev._ann_start_var.set(start_val)
            ev._ann_end_var.set(end_val)

            assert ev.apply_annotation_properties() is False
            assert window._error_key == "error.annotation.invalid_range"
            assert "intervalo de tempo válido" in window._error_lbl.cget("text")
            assert ev.annotation_store.get(rect_ann.id) == original

        # RNF-06: erro retraduz para ingles
        window.select_language("English")
        host.update()
        assert "valid time range" in window._error_lbl.cget("text")
    finally:
        window.close()
        import gc

        gc.collect()
    assert list(temp_dir.glob(f"{SESSION_DIR_PREFIX}*")) == []


def test_editor_view_invalid_range_preserves_unchecked_full_gif_and_enabled_time_fields(
    tk_root: object,
    isolated_config_dir: object,
    tmp_path: object,
) -> None:
    """Regressao B-008: erro de intervalo mantem checkbox desmarcada e campos editaveis."""
    import gc
    import tkinter as tk
    from pathlib import Path
    from typing import cast

    from PIL import Image

    from litegif.app import create_app_context
    from litegif.core.capture import CaptureTargetService
    from litegif.core.models import Region
    from litegif.core.session import SESSION_DIR_PREFIX
    from litegif.platform.contracts import MonitorInfo, PermissionStatus, WindowInfo
    from litegif.ui.main_window import MainWindow

    class _StubCap:
        def list_monitors(self) -> list[MonitorInfo]:
            return [MonitorInfo(1, "Monitor 1", Region(0, 0, 800, 600), is_primary=True)]

        def grab(self, region: Region) -> Image.Image:
            return Image.new("RGB", (region.width, region.height))

    class _StubWin:
        def list_windows(self) -> list[WindowInfo]:
            return []

    class _StubPerm:
        def check_screen_recording(self) -> PermissionStatus:
            return PermissionStatus(granted=True, message_key="")

    cfg_dir = cast(Path, isolated_config_dir)
    temp_dir = cast(Path, tmp_path) / "sessions"
    temp_dir.mkdir()
    ctx = create_app_context(cfg_dir, system_locale="pt_BR", temp_dir=temp_dir)
    service = CaptureTargetService(
        screen_capturer=_StubCap(),
        window_provider=_StubWin(),
        permission_checker=_StubPerm(),
    )
    host = cast(tk.Tk, tk.Toplevel(cast(tk.Tk, tk_root)))
    host.withdraw()
    window = MainWindow(
        root=host,
        i18n=ctx.i18n,
        settings_store=ctx.settings_store,
        settings=ctx.settings,
        capture_service=service,
        session_manager=ctx.session_manager,
    )
    try:
        session = window.session_manager.create_session(width=160, height=90)
        for idx in range(5):
            img = Image.new("RGB", (160, 90), color=(40, 80, 120))
            try:
                window.session_manager.add_frame(
                    session, img, timestamp_ms=idx * 200, duration_ms=200
                )
            finally:
                img.close()
        window.session_manager.save_manifest(session)

        window.open_editor_for_session(session)
        host.update()
        ev = window.editor_view

        # 1. Cria anotacao com "Exibir no GIF inteiro" marcado
        rect_ann = ev.add_rect_annotation()
        assert rect_ann is not None
        assert rect_ann.full_gif is True
        assert ev._ann_full_gif_var.get() is True

        # 2. Desmarca checkbox uma unica vez e tenta aplicar intervalos invalidos
        ev._ann_full_gif_var.set(False)
        ev._on_full_gif_toggled()
        for bad_start, bad_end in [("0.6", "0.2"), ("-0.5", "0.5")]:
            ev._ann_start_var.set(bad_start)
            ev._ann_end_var.set(bad_end)
            assert ev.apply_annotation_properties() is False
            assert window._error_key == "error.annotation.invalid_range"
            assert "intervalo de tempo válido" in window._error_lbl.cget("text")
            # B-008: checkbox continua desmarcada, campos habilitados e valores preservados
            assert ev._ann_full_gif_var.get() is False
            assert not ev._ann_start_entry.instate(["disabled"])
            assert not ev._ann_end_entry.instate(["disabled"])
            assert ev._ann_start_var.get() == bad_start
            assert ev._ann_end_var.get() == bad_end
            stored = ev.annotation_store.get(rect_ann.id)
            assert stored is not None and stored.full_gif is True

        # RNF-06: retraduz erro em ingles preservando checkbox desmarcada e campos habilitados
        window.select_language("English")
        host.update()
        assert "valid time range" in window._error_lbl.cget("text")
        assert ev._ann_full_gif_var.get() is False
        assert not ev._ann_start_entry.instate(["disabled"])
        assert not ev._ann_end_entry.instate(["disabled"])

        # 3. Corrige os valores diretamente sem precisar desmarcar a checkbox novamente
        ev._ann_start_var.set("0.2")
        ev._ann_end_var.set("0.6")
        assert ev.apply_annotation_properties() is True
        assert window._error_key is None
        updated = ev.annotation_store.get(rect_ann.id)
        assert updated is not None
        assert updated.full_gif is False
        assert (updated.start_ms, updated.end_ms) == (200, 600)
    finally:
        window.close()
        gc.collect()
    assert list(temp_dir.glob(f"{SESSION_DIR_PREFIX}*")) == []
