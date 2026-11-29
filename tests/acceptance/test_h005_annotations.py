"""Testes de aceitacao da historia H-005 (RF-05, RNF-04 e RNF-06)."""

from __future__ import annotations

import gc
import hashlib
import json
import string
import tkinter as tk
from collections.abc import Iterator
from pathlib import Path
from types import SimpleNamespace
from typing import cast

import pytest
from PIL import Image, ImageChops

from litegif.app import create_app_context
from litegif.core.annotations import AnnotationKind
from litegif.core.capture import CaptureTargetService, RecordingController
from litegif.core.errors import LiteGifError
from litegif.core.i18n import SUPPORTED_LANGUAGES, locales_directory
from litegif.core.models import RecordingSession, Region
from litegif.core.renderer import FrameRenderer
from litegif.core.session import SESSION_DIR_PREFIX, SessionManager
from litegif.platform.contracts import MonitorInfo, PermissionStatus, WindowInfo
from litegif.ui.main_window import MainWindow


@pytest.fixture(autouse=True)
def _collect_tk_vars_on_main_thread() -> Iterator[None]:
    """Garante coleta de tk.Variable na main thread antes/depois de testes com Tk."""
    gc.collect()
    yield
    gc.collect()


class _StubCapturer:
    def list_monitors(self) -> list[MonitorInfo]:
        return [
            MonitorInfo(
                id=1,
                name="Monitor 1",
                region=Region(0, 0, 1280, 720),
                is_primary=True,
            )
        ]

    def grab(self, region: Region) -> Image.Image:
        return Image.new("RGB", (region.width, region.height), color=(40, 80, 120))


class _StubWindowProvider:
    def list_windows(self) -> list[WindowInfo]:
        return []


class _StubPermissionChecker:
    def check_screen_recording(self) -> PermissionStatus:
        return PermissionStatus(granted=True, message_key="")


def _new_host(tk_root: tk.Tk) -> tk.Tk:
    host = tk.Toplevel(tk_root)
    host.withdraw()
    return cast(tk.Tk, host)


def _leftover_session_dirs(temp_dir: Path) -> list[Path]:
    if not temp_dir.exists():
        return []
    return [
        p
        for p in temp_dir.iterdir()
        if p.is_dir() and p.name.startswith(SESSION_DIR_PREFIX)
    ]


def _placeholders(template: str) -> set[str]:
    names: set[str] = set()
    for _, field_name, _, _ in string.Formatter().parse(template):
        if field_name is not None:
            assert field_name.strip()
            names.add(field_name)
    return names


def _create_colored_session(
    sm: SessionManager,
    colors: list[tuple[int, int, int]],
    *,
    width: int = 240,
    height: int = 160,
    step_ms: int = 200,
) -> RecordingSession:
    session = sm.create_session(width=width, height=height)
    for idx, color in enumerate(colors):
        img = Image.new("RGB", (width, height), color=color)
        try:
            sm.add_frame(session, img, timestamp_ms=idx * step_ms, duration_ms=step_ms)
        finally:
            img.close()
    sm.save_manifest(session)
    return session


def _build_window(
    tk_root: tk.Tk,
    config_dir: Path,
    temp_dir: Path,
    *,
    confirm_discard=None,
    system_locale: str = "pt_BR",
) -> tuple[tk.Tk, MainWindow, SessionManager]:
    cap = _StubCapturer()
    ctx = create_app_context(config_dir, system_locale=system_locale, temp_dir=temp_dir)
    service = CaptureTargetService(
        screen_capturer=cap,
        window_provider=_StubWindowProvider(),
        permission_checker=_StubPermissionChecker(),
    )
    controller = RecordingController(
        screen_capturer=cap,
        session_manager=ctx.session_manager,
        fps=30,
        countdown_seconds=0,
        countdown_step_seconds=0.0,
    )
    host = _new_host(tk_root)
    window = MainWindow(
        root=host,
        i18n=ctx.i18n,
        settings_store=ctx.settings_store,
        settings=ctx.settings,
        capture_service=service,
        session_manager=ctx.session_manager,
        recording_controller=controller,
        confirm_discard=confirm_discard,
    )
    return host, window, ctx.session_manager


def _hash_pngs(session: RecordingSession) -> dict[str, str]:
    return {
        p.name: hashlib.sha256(p.read_bytes()).hexdigest()
        for p in sorted(session.frames_dir.glob("*.png"))
    }


def _images_differ(a: Image.Image, b: Image.Image) -> bool:
    diff = ImageChops.difference(a.convert("RGB"), b.convert("RGB"))
    return diff.getbbox() is not None


def test_ct_h005_01_add_move_resize_recolor_annotations(
    isolated_config_dir: Path,
    tmp_path: Path,
    tk_root: tk.Tk,
) -> None:
    """CT-H-005-01 (CA-1): adiciona texto, seta e retangulo; move, redimensiona e troca cor."""
    temp_dir = tmp_path / "sessions"
    temp_dir.mkdir()
    host, window, sm = _build_window(tk_root, isolated_config_dir, temp_dir)
    try:
        session = _create_colored_session(sm, [(20, 30, 40), (30, 40, 50)], step_ms=200)
        window.open_editor_for_session(session)
        host.update_idletasks()
        ev = window.editor_view

        # Adiciona texto, seta e retangulo.
        ev._ann_text_var.set("Clique aqui")
        ann_text = ev.add_text_annotation()
        ann_arrow = ev.add_arrow_annotation()
        ann_rect = ev.add_rect_annotation()
        assert ann_text is not None and ann_text.kind == AnnotationKind.TEXT
        assert ann_arrow is not None and ann_arrow.kind == AnnotationKind.ARROW
        assert ann_rect is not None and ann_rect.kind == AnnotationKind.RECT
        assert ev.annotation_store.count == 3
        assert {ann_text.id, ann_arrow.id, ann_rect.id}.issubset(ev._rendered_annotation_ids)

        # Seleciona retangulo e move diretamente no canvas (arraste de mouse).
        ev.select_annotation(ann_rect.id)
        before_rect = ev.annotation_store.get(ann_rect.id)
        assert before_rect is not None
        mid_cx, mid_cy = ev._source_to_canvas(
            (before_rect.x + before_rect.x2) / 2,
            (before_rect.y + before_rect.y2) / 2,
        )
        dst_cx, dst_cy = ev._source_to_canvas(
            (before_rect.x + before_rect.x2) / 2 + 20,
            (before_rect.y + before_rect.y2) / 2 + 12,
        )
        ev._on_canvas_press(SimpleNamespace(x=mid_cx, y=mid_cy))  # type: ignore[arg-type]
        ev._on_canvas_drag(SimpleNamespace(x=dst_cx, y=dst_cy))  # type: ignore[arg-type]
        ev._on_canvas_release(SimpleNamespace(x=dst_cx, y=dst_cy))  # type: ignore[arg-type]

        moved_rect = ev.annotation_store.get(ann_rect.id)
        assert moved_rect is not None
        assert moved_rect.x > before_rect.x
        assert moved_rect.y > before_rect.y

        # Redimensiona pela alca final (resize_end) arrastando no canvas.
        hx2, hy2 = ev._source_to_canvas(moved_rect.x2, moved_rect.y2)
        new_hx2, new_hy2 = ev._source_to_canvas(moved_rect.x2 + 25, moved_rect.y2 + 15)
        ev._on_canvas_press(SimpleNamespace(x=hx2, y=hy2))  # type: ignore[arg-type]
        ev._on_canvas_drag(SimpleNamespace(x=new_hx2, y=new_hy2))  # type: ignore[arg-type]
        ev._on_canvas_release(SimpleNamespace(x=new_hx2, y=new_hy2))  # type: ignore[arg-type]

        resized_rect = ev.annotation_store.get(ann_rect.id)
        assert resized_rect is not None
        assert resized_rect.x2 > moved_rect.x2
        assert resized_rect.y2 > moved_rect.y2

        # Troca cor no seletor localizado (Azul -> #2563eb) e aplica imediatamente.
        ev._ann_color_var.set("Azul")
        ev._on_annotation_color_selected(None)
        recolored = ev.annotation_store.get(ann_rect.id)
        assert recolored is not None
        assert recolored.color == "#2563eb"

        # Tambem valida movimentacao, resize e cor em texto e seta.
        ev.select_annotation(ann_text.id)
        ev.move_selected_annotation(10, -5)
        ev.resize_selected_annotation(x=15, y=15, x2=180, y2=65)
        ev._ann_color_var.set("Verde")
        ev._on_annotation_color_selected(None)
        upd_text = ev.annotation_store.get(ann_text.id)
        assert upd_text is not None
        assert upd_text.color == "#22c55e"
        assert upd_text.font_size != ann_text.font_size

        ev.select_annotation(ann_arrow.id)
        ev.move_selected_annotation(-8, 6)
        ev.resize_selected_annotation(x=10, y=120, x2=210, y2=20)
        ev._ann_color_var.set("Amarelo")
        ev._on_annotation_color_selected(None)
        upd_arrow = ev.annotation_store.get(ann_arrow.id)
        assert upd_arrow is not None
        assert upd_arrow.color == "#f59e0b"
        assert (upd_arrow.x, upd_arrow.y, upd_arrow.x2, upd_arrow.y2) == (10, 120, 210, 20)
    finally:
        window.close()
    assert _leftover_session_dirs(temp_dir) == []


def test_ct_h005_02_time_range_and_full_gif_visibility(
    isolated_config_dir: Path,
    tmp_path: Path,
    tk_root: tk.Tk,
) -> None:
    """CT-H-005-02 (CA-2): intervalo start/end vs Exibir no GIF inteiro na UI e no FrameRenderer."""
    temp_dir = tmp_path / "sessions"
    temp_dir.mkdir()
    host, window, sm = _build_window(tk_root, isolated_config_dir, temp_dir)
    colors = [(30, 30, 30)] * 5
    try:
        session = _create_colored_session(sm, colors, step_ms=200)  # frames em 0,200,400,600,800
        window.open_editor_for_session(session)
        host.update_idletasks()
        ev = window.editor_view
        assert ev.playback is not None

        ann = ev.add_rect_annotation()
        assert ann is not None
        assert ann.full_gif is True

        # Desmarca "Exibir no GIF inteiro" e define intervalo [0,2 s .. 0,6 s] com virgula decimal.
        ev._ann_full_gif_var.set(False)
        ev._on_full_gif_toggled()
        ev._ann_start_var.set("0,2")
        ev._ann_end_var.set("0,6")
        assert ev.apply_annotation_properties() is True

        updated = ev.annotation_store.get(ann.id)
        assert updated is not None
        assert updated.full_gif is False
        assert (updated.start_ms, updated.end_ms) == (200, 600)

        renderer = FrameRenderer()
        base = Image.new("RGB", (240, 160), color=(30, 30, 30))
        try:
            # Verifica cada quadro tanto na pre-visualizacao quanto no FrameRenderer (exportacao).
            for idx, expected_visible in enumerate([False, True, True, True, False]):
                ev.playback.seek_index(idx)
                ev._render_current_frame()
                assert (ann.id in ev._rendered_annotation_ids) is expected_visible

                ts_ms = idx * 200
                rendered = renderer.render_frame(base, ev.annotation_store.items, ts_ms)
                try:
                    assert _images_differ(base, rendered) is expected_visible
                finally:
                    rendered.close()

            # Remarca "Exibir no GIF inteiro" -> aparece em todos os quadros (0 ms e 800 ms tambem).
            ev.select_annotation(ann.id)
            ev._ann_full_gif_var.set(True)
            ev._on_full_gif_toggled()
            for idx in range(5):
                ev.playback.seek_index(idx)
                ev._render_current_frame()
                assert ann.id in ev._rendered_annotation_ids
                rendered = renderer.render_frame(base, ev.annotation_store.items, idx * 200)
                try:
                    assert _images_differ(base, rendered) is True
                finally:
                    rendered.close()
        finally:
            base.close()
    finally:
        window.close()
    assert _leftover_session_dirs(temp_dir) == []


def test_ct_h005_03_remove_selected_annotation(
    isolated_config_dir: Path,
    tmp_path: Path,
    tk_root: tk.Tk,
) -> None:
    """CT-H-005-03 (CA-3): remover anotacao desaparece imediatamente da UI e do FrameRenderer."""
    temp_dir = tmp_path / "sessions"
    temp_dir.mkdir()
    host, window, sm = _build_window(tk_root, isolated_config_dir, temp_dir)
    try:
        session = _create_colored_session(sm, [(25, 25, 25), (25, 25, 25)], step_ms=200)
        window.open_editor_for_session(session)
        host.update_idletasks()
        ev = window.editor_view

        ann_rect = ev.add_rect_annotation()
        ann_arrow = ev.add_arrow_annotation()
        assert ann_rect is not None and ann_arrow is not None
        assert ev.annotation_store.count == 2

        # Seleciona e remove o retangulo; seta permanece ativa.
        ev.select_annotation(ann_rect.id)
        assert not ev._ann_remove_btn.instate(["disabled"])
        assert ev.remove_selected_annotation() is True

        assert ev.annotation_store.count == 1
        assert ev.annotation_store.get(ann_rect.id) is None
        assert ann_rect.id not in ev._rendered_annotation_ids
        assert ann_arrow.id in ev._rendered_annotation_ids
        assert ev.selected_annotation_id is None
        assert ev._ann_remove_btn.instate(["disabled"])

        # Remove tambem a seta: quadro renderizado fica identico ao quadro original (sem anotacao).
        ev.select_annotation(ann_arrow.id)
        assert ev.remove_selected_annotation() is True
        assert ev.annotation_store.count == 0
        assert ev._rendered_annotation_ids == set()

        base = Image.new("RGB", (240, 160), color=(25, 25, 25))
        try:
            rendered = FrameRenderer().render_frame(base, ev.annotation_store.items, 0)
            try:
                assert _images_differ(base, rendered) is False
            finally:
                rendered.close()
        finally:
            base.close()
    finally:
        window.close()
    assert _leftover_session_dirs(temp_dir) == []


def test_ct_h005_04_blocks_empty_text_on_create_and_edit(
    isolated_config_dir: Path,
    tmp_path: Path,
    tk_root: tk.Tk,
) -> None:
    """CT-H-005-04 (CA-4): bloqueia texto vazio/espacos ao criar e ao sair da edicao."""
    temp_dir = tmp_path / "sessions"
    temp_dir.mkdir()
    host, window, sm = _build_window(tk_root, isolated_config_dir, temp_dir, system_locale="pt_BR")
    try:
        session = _create_colored_session(sm, [(15, 25, 35)], step_ms=200)
        window.open_editor_for_session(session)
        host.update_idletasks()
        ev = window.editor_view

        # 1) Criacao com vazio ou apenas espacos/tabs nao cria elemento quebrado e orienta.
        for bad in ("", "   ", "\t \n "):
            ev._ann_text_var.set(bad)
            assert ev.add_text_annotation() is None
            assert ev.annotation_store.count == 0
            assert window._error_key == "error.annotation.empty_text"
            assert "ao menos um caractere" in window._error_lbl.cget("text")

        # 2) Cria texto valido -> limpa erro.
        ev._ann_text_var.set("Passo 1")
        ann = ev.add_text_annotation()
        assert ann is not None
        assert window._error_key is None
        assert ev.annotation_store.count == 1

        # 3) Esvazia texto e sai do campo (<FocusOut>) -> bloqueia e restaura "Passo 1".
        ev.select_annotation(ann.id)
        ev._ann_text_var.set("   ")
        ev._on_text_entry_focus_out(None)
        assert window._error_key == "error.annotation.empty_text"
        kept = ev.annotation_store.get(ann.id)
        assert kept is not None and kept.text == "Passo 1"
        assert ev._ann_text_var.get() == "Passo 1"

        # 4) Esvazia texto e confirma com <Return> -> tambem bloqueia e preserva "Passo 1".
        ev._ann_text_var.set("")
        ev._on_text_entry_commit(None)
        assert window._error_key == "error.annotation.empty_text"
        kept_after = ev.annotation_store.get(ann.id)
        assert kept_after is not None and kept_after.text == "Passo 1"
    finally:
        window.close()
    assert _leftover_session_dirs(temp_dir) == []


def test_ct_h005_05_invalid_range_color_accents_and_canvas_bounds(
    isolated_config_dir: Path,
    tmp_path: Path,
    tk_root: tk.Tk,
) -> None:
    """CT-H-005-05 (Erro/Limites): intervalo invalido, cor invalida, acentos e clamp de bordas."""
    temp_dir = tmp_path / "sessions"
    temp_dir.mkdir()
    host, window, sm = _build_window(tk_root, isolated_config_dir, temp_dir)
    try:
        session = _create_colored_session(
            sm, [(20, 20, 20)] * 4, width=200, height=120, step_ms=200
        )
        window.open_editor_for_session(session)
        host.update_idletasks()
        ev = window.editor_view

        label = "Atenção: ação #1 — 100%!"
        ann = ev.add_text_annotation(label)
        assert ann is not None
        assert ann.text == label

        # Renderizacao com acentos e simbolos especiais no Pillow nao falha e desenha pixels.
        base = Image.new("RGB", (200, 120), color=(20, 20, 20))
        try:
            rendered = FrameRenderer().render_frame(base, ev.annotation_store.items, 0)
            try:
                assert _images_differ(base, rendered) is True
            finally:
                rendered.close()
        finally:
            base.close()

        # Intervalos invalidos (nao numerico, negativo, inicio > fim) sao rejeitados com erro.
        for bad_start, bad_end in [("abc", "0.5"), ("-0.5", "0.5"), ("0.6", "0.2")]:
            ev._ann_full_gif_var.set(False)
            ev._on_full_gif_toggled()
            ev._ann_start_var.set(bad_start)
            ev._ann_end_var.set(bad_end)
            assert ev.apply_annotation_properties() is False
            assert window._error_key == "error.annotation.invalid_range"

        # Cor invalida no dominio levanta LiteGifError("error.annotation.invalid_color").
        with pytest.raises(LiteGifError) as exc_color:
            ev.annotation_store.update(ann.id, color="not-a-color")
        assert exc_color.value.code == "error.annotation.invalid_color"

        # Mover muito alem das bordas faz clamp dentro de [0..200] x [0..120].
        rect = ev.add_rect_annotation()
        assert rect is not None
        ev.select_annotation(rect.id)
        moved_neg = ev.move_selected_annotation(-5000, -5000)
        assert moved_neg is not None
        assert min(moved_neg.x, moved_neg.x2) == 0
        assert min(moved_neg.y, moved_neg.y2) == 0

        moved_pos = ev.move_selected_annotation(5000, 5000)
        assert moved_pos is not None
        assert max(moved_pos.x, moved_pos.x2) == 200
        assert max(moved_pos.y, moved_pos.y2) == 120
    finally:
        window.close()
    assert _leftover_session_dirs(temp_dir) == []


def test_ct_h005_06_annotations_with_cuts_and_scaled_renderer(
    isolated_config_dir: Path,
    tmp_path: Path,
    tk_root: tk.Tk,
) -> None:
    """CT-H-005-06 (Integracao): anotacoes respeitam cortes (H-004) e escala no FrameRenderer."""
    temp_dir = tmp_path / "sessions"
    temp_dir.mkdir()
    host, window, sm = _build_window(tk_root, isolated_config_dir, temp_dir)
    try:
        session = _create_colored_session(
            sm, [(10, 10, 10)] * 5, width=320, height=180, step_ms=200
        )  # 0, 200, 400, 600, 800
        window.open_editor_for_session(session)
        host.update_idletasks()
        ev = window.editor_view
        assert ev.playback is not None

        # Aplica trim [200, 800) mantendo quadros originais em 200, 400, 600 ms.
        assert ev.apply_trim(200, 800) is True
        ann = ev.add_arrow_annotation()
        assert ann is not None
        ev._ann_full_gif_var.set(False)
        ev._on_full_gif_toggled()
        ev._ann_start_var.set("0.4")
        ev._ann_end_var.set("0.6")
        assert ev.apply_annotation_properties() is True

        # Quadro ativo 0 (200 ms): oculta; quadro ativo 1 (400 ms): visivel.
        ev.playback.seek_index(0)
        ev._render_current_frame()
        assert ann.id not in ev._rendered_annotation_ids

        ev.playback.seek_index(1)
        ev._render_current_frame()
        assert ann.id in ev._rendered_annotation_ids

        # FrameRenderer com source_size=(320, 180) em (160, 90) nao muta a imagem original.
        small = Image.new("RGB", (160, 90), color=(10, 10, 10))
        before_bytes = small.tobytes()
        try:
            out = FrameRenderer().render_frame(
                small,
                ev.annotation_store.items,
                400,
                source_size=(320, 180),
            )
            try:
                assert small.tobytes() == before_bytes
                assert out.size == (160, 90)
                assert _images_differ(small, out) is True
            finally:
                out.close()
        finally:
            small.close()
    finally:
        window.close()
    assert _leftover_session_dirs(temp_dir) == []


def test_ct_h005_07_non_destructive_disk_and_temp_cleanup(
    isolated_config_dir: Path,
    tmp_path: Path,
    tk_root: tk.Tk,
) -> None:
    """CT-H-005-07 (RNF-04): anotacoes nao alteram PNGs em disco e descarte limpa temporarios."""
    temp_dir = tmp_path / "sessions"
    temp_dir.mkdir()
    _, window, sm = _build_window(
        tk_root,
        isolated_config_dir,
        temp_dir,
        confirm_discard=lambda _t, _m: True,
    )
    try:
        session = _create_colored_session(sm, [(10, 20, 30), (40, 50, 60), (70, 80, 90)])
        before_hashes = _hash_pngs(session)
        before_frames = len(session.frames)

        window.open_editor_for_session(session)
        ev = window.editor_view
        ev._ann_text_var.set("Destaque")
        ev.add_text_annotation()
        ev.add_arrow_annotation()
        ev.add_rect_annotation()
        ev.move_selected_annotation(15, 10)
        ev.resize_selected_annotation(x=10, y=10, x2=100, y2=80)

        assert _hash_pngs(session) == before_hashes
        assert len(session.frames) == before_frames

        assert ev.request_discard() is True
        assert ev.annotation_store.count == 0
        assert ev.selected_annotation_id is None
        assert _leftover_session_dirs(temp_dir) == []
    finally:
        window.close()
    assert _leftover_session_dirs(temp_dir) == []


def test_ct_h005_08_live_language_switch_annotations_and_errors(
    isolated_config_dir: Path,
    tmp_path: Path,
    tk_root: tk.Tk,
) -> None:
    """CT-H-005-08 (RF-05/RF-08/RNF-06): troca PT-BR/EN atualiza painel, cores e erros."""
    temp_dir = tmp_path / "sessions"
    temp_dir.mkdir()
    host, window, sm = _build_window(tk_root, isolated_config_dir, temp_dir, system_locale="pt_BR")
    try:
        session = _create_colored_session(sm, [(15, 15, 15), (25, 25, 25)], step_ms=200)
        window.open_editor_for_session(session)
        ev = window.editor_view

        ann = ev.add_rect_annotation()
        assert ann is not None
        ev._ann_color_var.set("Azul")
        ev._on_annotation_color_selected(None)
        # Dispara erro de texto vazio para validar retraducao ao vivo do banner.
        assert ev.add_text_annotation("") is None

        assert ev._ann_frame.cget("text") == "Anotações"
        assert ev._add_text_btn.cget("text") == "+ Texto"
        assert ev._add_arrow_btn.cget("text") == "+ Seta"
        assert ev._add_rect_btn.cget("text") == "+ Retângulo"
        assert ev._ann_full_gif_chk.cget("text") == "Exibir no GIF inteiro"
        assert ev._ann_apply_btn.cget("text") == "Aplicar"
        assert ev._ann_remove_btn.cget("text") == "Remover"
        assert ev._ann_color_var.get() == "Azul"
        assert "ao menos um caractere" in window._error_lbl.cget("text")

        # Troca ao vivo para English mantendo a cor selecionada (#2563eb -> Blue).
        window.select_language("English")
        host.update()

        assert ev._ann_frame.cget("text") == "Annotations"
        assert ev._add_text_btn.cget("text") == "+ Text"
        assert ev._add_arrow_btn.cget("text") == "+ Arrow"
        assert ev._add_rect_btn.cget("text") == "+ Rectangle"
        assert ev._ann_full_gif_chk.cget("text") == "Show on full GIF"
        assert ev._ann_apply_btn.cget("text") == "Apply"
        assert ev._ann_remove_btn.cget("text") == "Remove"
        assert ev._ann_color_var.get() == "Blue"
        assert "at least one character" in window._error_lbl.cget("text")

        # Volta para Portugues (Brasil).
        window.select_language("Português (Brasil)")
        host.update()
        assert ev._ann_frame.cget("text") == "Anotações"
        assert ev._ann_color_var.get() == "Azul"
    finally:
        window.close()
    assert _leftover_session_dirs(temp_dir) == []


def test_ct_h005_09_rnf06_annotations_i18n_parity() -> None:
    """CT-H-005-09 (RNF-06): paridade 100% pt-BR/en nas chaves de anotacoes e erros."""
    loc_dir = locales_directory()
    catalogs = {
        lang: json.loads((loc_dir / f"{lang}.json").read_text(encoding="utf-8"))
        for lang in SUPPORTED_LANGUAGES
    }
    pt_br = catalogs["pt-BR"]
    en = catalogs["en"]

    assert set(pt_br.keys()) == set(en.keys())
    required_keys = {
        "editor.ann.section",
        "editor.ann.add_text",
        "editor.ann.add_arrow",
        "editor.ann.add_rect",
        "editor.ann.text_label",
        "editor.ann.color_label",
        "editor.ann.color.red",
        "editor.ann.color.yellow",
        "editor.ann.color.green",
        "editor.ann.color.blue",
        "editor.ann.color.white",
        "editor.ann.color.black",
        "editor.ann.full_gif",
        "editor.ann.start_label",
        "editor.ann.end_label",
        "editor.ann.apply",
        "editor.ann.remove",
        "error.annotation.empty_text",
        "error.annotation.invalid_color",
        "error.annotation.invalid_range",
    }
    assert required_keys.issubset(pt_br.keys())
    for key in required_keys:
        assert pt_br[key].strip()
        assert en[key].strip()
        assert _placeholders(pt_br[key]) == _placeholders(en[key])


def test_ct_b007_01_non_finite_time_range_shows_error_without_overflow(
    isolated_config_dir: Path,
    tmp_path: Path,
    tk_root: tk.Tk,
) -> None:
    """CT-B-007-01 (B-007): inf/-inf/nan/1e308 em Inicio/Fim exibem erro sem OverflowError."""
    temp_dir = tmp_path / "sessions"
    temp_dir.mkdir()
    host, window, sm = _build_window(tk_root, isolated_config_dir, temp_dir, system_locale="pt_BR")
    try:
        session = _create_colored_session(sm, [(20, 20, 20)] * 4, step_ms=200)
        window.open_editor_for_session(session)
        host.update_idletasks()
        ev = window.editor_view

        ann = ev.add_rect_annotation()
        assert ann is not None
        original = ev.annotation_store.get(ann.id)

        for start_val, end_val in [
            ("inf", "1.0"),
            ("-inf", "1.0"),
            ("0.0", "Infinity"),
            ("nan", "0.5"),
            ("1e308", "1.0"),
            ("0.0", "1e309"),
        ]:
            window.clear_error()
            ev._ann_full_gif_var.set(False)
            ev._on_full_gif_toggled()
            ev._ann_start_var.set(start_val)
            ev._ann_end_var.set(end_val)
            assert ev.apply_annotation_properties() is False
            assert window._error_key == "error.annotation.invalid_range"
            assert ev.annotation_store.get(ann.id) == original

        # Entrada valida posterior aplica normalmente e limpa erro.
        ev._ann_full_gif_var.set(False)
        ev._on_full_gif_toggled()
        ev._ann_start_var.set("0,2")
        ev._ann_end_var.set("0,6")
        assert ev.apply_annotation_properties() is True
        assert window._error_key is None
        updated = ev.annotation_store.get(ann.id)
        assert updated is not None and (updated.start_ms, updated.end_ms) == (200, 600)
    finally:
        window.close()
    assert _leftover_session_dirs(temp_dir) == []


def test_ct_b008_01_invalid_range_keeps_checkbox_unchecked_and_fields_editable(
    isolated_config_dir: Path,
    tmp_path: Path,
    tk_root: tk.Tk,
) -> None:
    """CT-B-008-01 (B-008): erro de intervalo mantem checkbox desmarcada e campos editaveis."""
    temp_dir = tmp_path / "sessions"
    temp_dir.mkdir()
    host, window, sm = _build_window(tk_root, isolated_config_dir, temp_dir, system_locale="pt_BR")
    try:
        session = _create_colored_session(sm, [(20, 20, 20)] * 5, step_ms=200)
        window.open_editor_for_session(session)
        host.update_idletasks()
        ev = window.editor_view

        ann = ev.add_text_annotation("Passo 1")
        assert ann is not None
        assert ev._ann_full_gif_var.get() is True

        # Desmarca a checkbox uma unica vez e dispara sequencia de erros de intervalo.
        ev._ann_full_gif_var.set(False)
        ev._on_full_gif_toggled()
        for bad_start, bad_end in [("abc", "0.5"), ("-0.5", "0.5"), ("inf", "0.5"), ("0.8", "0.2")]:
            ev._ann_start_var.set(bad_start)
            ev._ann_end_var.set(bad_end)
            assert ev.apply_annotation_properties() is False
            assert window._error_key == "error.annotation.invalid_range"
            assert ev._ann_full_gif_var.get() is False
            assert not ev._ann_start_entry.instate(["disabled"])
            assert not ev._ann_end_entry.instate(["disabled"])
            assert ev._ann_start_var.get() == bad_start
            assert ev._ann_end_var.get() == bad_end

        # Corrige diretamente sem precisar desmarcar a checkbox novamente.
        ev._ann_start_var.set("0.2")
        ev._ann_end_var.set("0.6")
        assert ev.apply_annotation_properties() is True
        assert window._error_key is None
        updated = ev.annotation_store.get(ann.id)
        assert updated is not None and updated.full_gif is False
        assert (updated.start_ms, updated.end_ms) == (200, 600)

        # Regressao colateral: texto vazio ainda restaura texto valido anterior.
        ev._ann_text_var.set("   ")
        assert ev.apply_annotation_properties() is False
        assert window._error_key == "error.annotation.empty_text"
        assert ev._ann_text_var.get() == "Passo 1"
    finally:
        window.close()
    assert _leftover_session_dirs(temp_dir) == []
