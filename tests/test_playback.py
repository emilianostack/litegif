"""Testes unitarios e de integracao da pre-visualizacao e EditorView (H-003)."""

from __future__ import annotations

import tkinter as tk
from pathlib import Path
from types import SimpleNamespace
from typing import cast

import pytest
from PIL import Image

from litegif.app import create_app_context
from litegif.core.capture import CaptureTargetService
from litegif.core.errors import LiteGifError
from litegif.core.models import RecordingSession, Region
from litegif.core.playback import (
    DEFAULT_CACHE_MAX_FRAMES,
    FrameCache,
    PlaybackController,
    compute_fit_size,
)
from litegif.core.session import SESSION_DIR_PREFIX, SessionManager
from litegif.platform.contracts import MonitorInfo, PermissionStatus, WindowInfo
from litegif.ui.main_window import MainWindow
from litegif.ui.widgets import (
    TimelineCanvas,
    canvas_x_from_ratio,
    format_timestamp_ms,
    ratio_from_canvas_x,
)


def _create_sample_session(
    tmp_path: Path,
    frame_count: int = 5,
    *,
    width: int = 160,
    height: int = 90,
    step_ms: int = 200,
) -> tuple[SessionManager, RecordingSession]:
    manager = SessionManager(base_temp_dir=tmp_path)
    session = manager.create_session(width=width, height=height)
    for idx in range(frame_count):
        color = ((idx * 50) % 256, (idx * 80) % 256, 120)
        img = Image.new("RGB", (width, height), color=color)
        try:
            manager.add_frame(
                session,
                img,
                timestamp_ms=idx * step_ms,
                duration_ms=step_ms,
            )
        finally:
            img.close()
    manager.save_manifest(session)
    return manager, session


def test_compute_fit_size_preserves_aspect_without_upscaling() -> None:
    assert compute_fit_size(800, 400, 400, 400) == (400, 200)
    assert compute_fit_size(200, 100, 800, 600) == (200, 100)
    assert compute_fit_size(100, 400, 200, 200) == (50, 200)


def test_frame_cache_enforces_lru_limit_of_30_frames(tmp_path: Path) -> None:
    manager, session = _create_sample_session(tmp_path, frame_count=35, width=64, height=48)
    cache = FrameCache()
    assert cache.max_entries == DEFAULT_CACHE_MAX_FRAMES == 30
    try:
        for frame in session.frames:
            img = cache.get_frame(session, frame, max_size=(32, 24))
            assert img.size == (32, 24)
        assert cache.size == 30

        # Reacessar quadro ja em cache nao aumenta tamanho
        cached_last = cache.get_frame(session, session.frames[-1], max_size=(32, 24))
        assert cached_last.size == (32, 24)
        assert cache.size == 30

        cache.clear()
        assert cache.size == 0
    finally:
        manager.cleanup_all_active()


def test_frame_cache_invalid_limit_and_missing_file_error(tmp_path: Path) -> None:
    with pytest.raises(ValueError):
        FrameCache(max_entries=0)

    manager, session = _create_sample_session(tmp_path, frame_count=1)
    try:
        session.frame_path(session.frames[0]).unlink()
        cache = FrameCache(max_entries=5)
        with pytest.raises(LiteGifError) as exc_info:
            cache.get_frame(session, session.frames[0])
        assert exc_info.value.code == "error.editor.frame_load_failed"
    finally:
        manager.cleanup_all_active()


def test_playback_controller_play_pause_seek_and_single_frame(tmp_path: Path) -> None:
    manager, session = _create_sample_session(tmp_path, frame_count=4, step_ms=250)
    ctrl = PlaybackController(session, loop=True)
    try:
        assert ctrl.frame_count == 4
        assert ctrl.total_duration_ms == 1000
        assert ctrl.current_index == 0
        assert ctrl.current_time_ms == 0
        assert ctrl.progress_ratio == 0.0

        # Play / advance / loop
        assert ctrl.play() is True
        assert ctrl.is_playing is True
        f1, delay = ctrl.advance_frame()
        assert f1 is not None and f1.index == 2
        assert delay == 250

        # Seek por tempo e ratio (inicio, meio, fim)
        ctrl.seek_time_ms(600)
        assert ctrl.current_index == 2
        ctrl.seek_ratio(1.0)
        assert ctrl.current_index == 3
        assert ctrl.progress_ratio == 1.0
        ctrl.seek_ratio(0.0)
        assert ctrl.current_index == 0
        assert ctrl.progress_ratio == 0.0

        # Loop ao passar do ultimo quadro
        ctrl.seek_index(3)
        wrapped, _ = ctrl.advance_frame()
        assert wrapped is not None and wrapped.index == 1

        # Toggle pause
        assert ctrl.toggle_play() is False
        assert ctrl.is_playing is False
    finally:
        ctrl.close()
        manager.cleanup_all_active()

    # Caso limite: sessao com apenas 1 quadro
    manager_one, session_one = _create_sample_session(tmp_path, frame_count=1, step_ms=100)
    ctrl_one = PlaybackController(session_one, loop=False)
    try:
        assert ctrl_one.frame_count == 1
        assert ctrl_one.progress_ratio == 0.0
        assert ctrl_one.seek_ratio(1.0) == session_one.frames[0]
        assert ctrl_one.play() is True
        frame, _ = ctrl_one.advance_frame()
        assert frame == session_one.frames[0]
        assert ctrl_one.is_playing is False
    finally:
        ctrl_one.close()
        manager_one.cleanup_all_active()


def test_timeline_math_and_timestamp_formatting() -> None:
    assert format_timestamp_ms(0) == "00:00.0"
    assert format_timestamp_ms(1250) == "00:01.2"
    assert format_timestamp_ms(65400) == "01:05.4"

    assert ratio_from_canvas_x(12, 224, padding=12) == 0.0
    assert ratio_from_canvas_x(112, 224, padding=12) == pytest.approx(0.5)
    assert ratio_from_canvas_x(212, 224, padding=12) == 1.0
    assert ratio_from_canvas_x(-50, 224, padding=12) == 0.0
    assert ratio_from_canvas_x(999, 224, padding=12) == 1.0
    assert canvas_x_from_ratio(0.5, 224, padding=12) == pytest.approx(112.0)


def _build_editor_window(
    tk_root: tk.Tk,
    config_dir: Path,
    temp_dir: Path,
    *,
    confirm_result: bool = True,
) -> tuple[tk.Tk, MainWindow, list[tuple[str, str]]]:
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

    confirm_calls: list[tuple[str, str]] = []

    def _confirm(title: str, message: str) -> bool:
        confirm_calls.append((title, message))
        return confirm_result

    ctx = create_app_context(config_dir, system_locale="pt_BR", temp_dir=temp_dir)
    service = CaptureTargetService(
        screen_capturer=_StubCap(),
        window_provider=_StubWin(),
        permission_checker=_StubPerm(),
    )
    host = cast(tk.Tk, tk.Toplevel(tk_root))
    host.withdraw()
    window = MainWindow(
        root=host,
        i18n=ctx.i18n,
        settings_store=ctx.settings_store,
        settings=ctx.settings,
        capture_service=service,
        session_manager=ctx.session_manager,
        confirm_discard=_confirm,
    )
    return host, window, confirm_calls


def test_editor_view_preview_play_pause_timeline_seek_and_retranslate(
    tk_root: tk.Tk,
    isolated_config_dir: Path,
    tmp_path: Path,
) -> None:
    temp_dir = tmp_path / "sessions"
    temp_dir.mkdir()
    host, window, _ = _build_editor_window(tk_root, isolated_config_dir, temp_dir)
    try:
        session = window.session_manager.create_session(width=120, height=80)
        for idx in range(4):
            img = Image.new("RGB", (120, 80), color=(idx * 60, 100, 200))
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
        assert window.is_editor_visible
        assert ev._canvas_image_id is not None
        assert ev._last_rendered_index == 0
        assert ev._play_pause_btn.cget("text") == "Reproduzir"
        assert "00:00.0 / 00:01.0" == ev._time_lbl.cget("text")
        assert ev._frame_lbl.cget("text") == "Quadro 1/4"

        # Arrastar cursor na linha do tempo atualiza quadro imediatamente
        ev.timeline.seek_at_x(9999)
        assert ev.playback is not None
        assert ev.playback.current_index == 3
        assert ev._last_rendered_index == 3
        assert ev._frame_lbl.cget("text") == "Quadro 4/4"

        ev.timeline.seek_at_x(0)
        assert ev.playback.current_index == 0
        assert ev._last_rendered_index == 0

        # Reproduzir agenda timer e muda botao para Pausar; tick avanca quadro; Pausar cancela timer
        assert ev.toggle_playback() is True
        assert ev._play_pause_btn.cget("text") == "Pausar"
        assert ev._play_after_id is not None

        ev._on_playback_tick()
        assert ev.playback.current_index == 1
        assert ev._last_rendered_index == 1

        # Troca de idioma ao vivo durante reproducao
        window.select_language("English")
        host.update()
        assert ev._play_pause_btn.cget("text") == "Pause"
        assert ev._discard_btn.cget("text") == "Discard"
        assert ev._frame_lbl.cget("text") == "Frame 2/4"

        assert ev.toggle_playback() is False
        assert ev._play_after_id is None
        assert ev._play_pause_btn.cget("text") == "Play"
    finally:
        window.close()
    assert list(temp_dir.glob(f"{SESSION_DIR_PREFIX}*")) == []


def test_editor_discard_cancelled_keeps_session_and_confirmed_deletes_temp_and_returns(
    tk_root: tk.Tk,
    isolated_config_dir: Path,
    tmp_path: Path,
) -> None:
    temp_dir = tmp_path / "sessions"
    temp_dir.mkdir()
    host, window, confirm_calls = _build_editor_window(
        tk_root,
        isolated_config_dir,
        temp_dir,
        confirm_result=False,
    )
    try:
        session = window.session_manager.create_session(width=80, height=60)
        img = Image.new("RGB", (80, 60), color=(20, 40, 60))
        try:
            window.session_manager.add_frame(session, img, timestamp_ms=0, duration_ms=100)
        finally:
            img.close()
        window.session_manager.save_manifest(session)

        window.open_editor_for_session(session)
        host.update()

        # Cancelar confirmacao mantem edicao e arquivos intactos
        assert window.editor_view.request_discard() is False
        assert len(confirm_calls) == 1
        assert window.is_editor_visible
        assert session.session_dir.exists()

        # Confirmar descarte remove arquivos temporarios e retorna para CaptureView
        window.editor_view._confirm_discard = lambda _t, _m: True
        assert window.editor_view.request_discard() is True
        assert not window.is_editor_visible
        assert window.active_recording_session is None
        assert window.capture_view.winfo_manager() == "pack"
        assert not session.session_dir.exists()
        assert list(temp_dir.glob(f"{SESSION_DIR_PREFIX}*")) == []
        assert window._status_lbl.cget("text") == "Pronto para gravar"
    finally:
        window.close()
    assert list(temp_dir.glob(f"{SESSION_DIR_PREFIX}*")) == []


def test_playback_skips_middle_cuts_and_respects_trim(tmp_path: Path) -> None:
    manager, session = _create_sample_session(tmp_path, frame_count=6, step_ms=200)
    ctrl = PlaybackController(session, loop=True)
    try:
        # Trim [200, 1200] (quadros 2..6) + corte no meio [400, 800] (remove quadros 3 e 4)
        ctrl.timeline.set_trim(200, 1200)
        ctrl.timeline.add_cut_range(400, 800)
        ctrl.sync_to_timeline()

        assert [f.index for f in ctrl.frames] == [2, 5, 6]
        assert ctrl.total_duration_ms == 600

        # Reproducao avanca pulando quadros 3 e 4 diretamente de 2 -> 5 -> 6 -> 2
        ctrl.seek_index(0)
        assert ctrl.current_frame is not None and ctrl.current_frame.index == 2
        f_next, _ = ctrl.advance_frame()
        assert f_next is not None and f_next.index == 5
        f_next2, _ = ctrl.advance_frame()
        assert f_next2 is not None and f_next2.index == 6
        f_loop, _ = ctrl.advance_frame()
        assert f_loop is not None and f_loop.index == 2

        # Seek dentro do trecho removido no meio (600ms = ratio 0.5 de 1200ms) pula para quadro 5
        jumped = ctrl.seek_original_ratio(0.5)
        assert jumped is not None and jumped.index == 5

        # Seek antes do trim vai ao primeiro quadro ativo (2)
        before = ctrl.seek_original_ratio(0.0)
        assert before is not None and before.index == 2
    finally:
        ctrl.close()
        manager.cleanup_all_active()


def test_editor_view_cuts_undo_restore_block_total_cut_and_retranslate(
    tk_root: tk.Tk,
    isolated_config_dir: Path,
    tmp_path: Path,
) -> None:
    temp_dir = tmp_path / "sessions"
    temp_dir.mkdir()
    host, window, _ = _build_editor_window(tk_root, isolated_config_dir, temp_dir)
    try:
        session = window.session_manager.create_session(width=120, height=80)
        for idx in range(5):
            img = Image.new("RGB", (120, 80), color=(idx * 50, 90, 180))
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
        assert ev.playback is not None

        # 1. Trim via marcadores arrastaveis na TimelineCanvas (mantem 200..1000ms -> 4 quadros)
        ev.timeline.drag_trim_start_to_ratio(0.2)
        assert ev.playback.frame_count == 4
        assert ev.playback.total_duration_ms == 800
        assert "00:00.8" in ev._time_lbl.cget("text")
        assert not ev._undo_btn.instate(["disabled"])
        assert not ev._restore_btn.instate(["disabled"])

        # 2. Seleciona intervalo no meio [400, 600] e clica em Remover trecho
        ev.set_cut_selection(400, 600)
        assert "00:00.4" in ev._selection_lbl.cget("text")
        assert ev.remove_selected_segment() is True
        assert [f.index for f in ev.playback.frames] == [2, 4, 5]
        assert ev.playback.total_duration_ms == 600

        # 3. Tentar remover todo o conteudo restante e bloqueado com erro traduzivel
        ev.set_cut_selection(200, 1000)
        assert ev.remove_selected_segment() is False
        assert [f.index for f in ev.playback.frames] == [2, 4, 5]
        assert "ao menos um trecho válido" in window._error_lbl.cget("text")

        # Troca de idioma ao vivo retraduz erro e botoes de corte imediatamente
        window.select_language("English")
        host.update()
        assert (
            window._error_lbl.cget("text")
            == "You must keep at least one valid segment in the recording."
        )
        assert ev._remove_seg_btn.cget("text") == "Remove segment"
        assert ev._undo_btn.cget("text") == "Undo"
        assert ev._restore_btn.cget("text") == "Restore original"

        # 4. Desfazer recupera o trecho do meio e limpa erro; Restaurar original recupera tudo
        assert ev.undo_cut() is True
        assert [f.index for f in ev.playback.frames] == [2, 3, 4, 5]
        assert window._error_lbl.cget("text") == ""

        assert ev.restore_original() is True
        assert [f.index for f in ev.playback.frames] == [1, 2, 3, 4, 5]
        assert ev.playback.total_duration_ms == 1000
    finally:
        window.close()
    assert list(temp_dir.glob(f"{SESSION_DIR_PREFIX}*")) == []


@pytest.mark.parametrize("corruption_mode", ["delete", "corrupt_bytes", "truncated_png"])
def test_playback_auto_pauses_and_cancels_timer_when_frame_load_fails(
    tk_root: tk.Tk,
    isolated_config_dir: Path,
    tmp_path: Path,
    corruption_mode: str,
) -> None:
    """Regressao B-004: falha ao carregar PNG de quadro durante reproducao pausa e cancela timer."""
    temp_dir = tmp_path / "sessions"
    temp_dir.mkdir()
    host, window, _ = _build_editor_window(tk_root, isolated_config_dir, temp_dir)
    try:
        session = window.session_manager.create_session(width=120, height=80)
        for idx in range(3):
            img = Image.new("RGB", (120, 80), color=(idx * 70, 120, 180))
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
        assert ev.playback is not None

        # Inicia reproducao ativa no quadro 0
        assert ev.play() is True
        assert ev.playback.is_playing is True
        assert ev._play_after_id is not None
        assert ev._play_pause_btn.cget("text") == "Pausar"

        # Remove ou corrompe o PNG do proximo quadro (indice 1) em disco
        next_frame_path = session.frame_path(session.frames[1])
        if corruption_mode == "delete":
            next_frame_path.unlink()
        elif corruption_mode == "corrupt_bytes":
            next_frame_path.write_bytes(b"not-a-valid-png")
        else:
            next_frame_path.write_bytes(b"\x89PNG\r\n\x1a\n\x00\x00\x00")

        # Tick de reproducao tenta carregar o proximo quadro: deve exibir erro e pausar
        ev._on_playback_tick()
        host.update()

        assert ev.playback.is_playing is False
        assert ev._play_after_id is None
        assert ev._play_pause_btn.cget("text") == "Reproduzir"
        assert window._error_lbl.cget("text") != ""
        assert "Não foi possível carregar" in window._error_lbl.cget("text")

        # RNF-06: troca de idioma retraduz erro e mantem botao em Play
        window.select_language("English")
        host.update()
        assert ev._play_pause_btn.cget("text") == "Play"
        assert "Could not load" in window._error_lbl.cget("text")
    finally:
        window.close()
    assert list(temp_dir.glob(f"{SESSION_DIR_PREFIX}*")) == []


def test_seek_during_active_playback_auto_pauses_on_missing_frame(
    tk_root: tk.Tk,
    isolated_config_dir: Path,
    tmp_path: Path,
) -> None:
    """Regressao B-004: seek para quadro ausente durante reproducao pausa e cancela timer."""
    temp_dir = tmp_path / "sessions"
    temp_dir.mkdir()
    host, window, _ = _build_editor_window(tk_root, isolated_config_dir, temp_dir)
    try:
        session = window.session_manager.create_session(width=120, height=80)
        for idx in range(3):
            img = Image.new("RGB", (120, 80), color=(idx * 70, 120, 180))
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
        assert ev.playback is not None
        assert ev.play() is True
        assert ev._play_after_id is not None

        session.frame_path(session.frames[2]).unlink()
        ev.seek_ratio(1.0)
        host.update()

        assert ev.playback.is_playing is False
        assert ev._play_after_id is None
        assert ev._play_pause_btn.cget("text") == "Reproduzir"
        assert "Não foi possível carregar" in window._error_lbl.cget("text")
    finally:
        window.close()
    assert list(temp_dir.glob(f"{SESSION_DIR_PREFIX}*")) == []


def test_timeline_canvas_releasing_shift_before_mouse_keeps_extending_selection(
    tk_root: tk.Tk,
) -> None:
    """Regressao B-005: soltar Shift durante arraste estende selecao sem seek nem ancora."""
    host = tk.Toplevel(tk_root)
    host.withdraw()
    seek_calls: list[float] = []
    sel_calls: list[tuple[float, float]] = []
    try:
        canvas = TimelineCanvas(
            host,
            on_seek_ratio=seek_calls.append,
            on_selection_changed=lambda s, e: sel_calls.append((s, e)),
        )
        canvas.pack(fill="x")
        canvas.set_duration_ms(1000)
        canvas.set_progress(0.1)
        host.update_idletasks()

        width = canvas._canvas_width()
        x_start = canvas_x_from_ratio(0.2, width, padding=canvas.TRACK_PADDING)
        x_mid = canvas_x_from_ratio(0.5, width, padding=canvas.TRACK_PADDING)
        x_end = canvas_x_from_ratio(0.7, width, padding=canvas.TRACK_PADDING)

        # Inicia selecao com Shift+Botao esquerdo
        canvas._handle_shift_press(SimpleNamespace(x=x_start))  # type: ignore[arg-type]
        assert canvas._drag_mode == "select"
        assert canvas._sel_anchor_ratio == pytest.approx(0.2)

        # Solta Shift antes de soltar o mouse (<B1-Motion> -> _handle_motion)
        canvas._handle_motion(SimpleNamespace(x=x_mid))  # type: ignore[arg-type]
        canvas._handle_motion(SimpleNamespace(x=x_end))  # type: ignore[arg-type]

        assert seek_calls == []
        assert canvas.progress == pytest.approx(0.1)
        assert sel_calls
        assert sel_calls[-1][0] == pytest.approx(0.2)
        assert sel_calls[-1][1] == pytest.approx(0.7)

        # Solta o botao do mouse: deve limpar _drag_mode e _sel_anchor_ratio
        canvas._handle_release(SimpleNamespace(x=x_end))  # type: ignore[arg-type]
        assert canvas._drag_mode is None
        assert canvas._sel_anchor_ratio is None

        # Movimento posterior com Shift sem novo Shift+press nao deve alterar selecao
        before_count = len(sel_calls)
        canvas._handle_shift_motion(SimpleNamespace(x=x_start))  # type: ignore[arg-type]
        assert len(sel_calls) == before_count
    finally:
        host.destroy()


def test_editor_view_shift_release_during_timeline_selection_updates_cut_without_seek(
    tk_root: tk.Tk,
    isolated_config_dir: Path,
    tmp_path: Path,
) -> None:
    """Regressao B-005 (integracao): selecao na EditorView apos soltar Shift remove trecho."""
    temp_dir = tmp_path / "sessions"
    temp_dir.mkdir()
    host, window, _ = _build_editor_window(tk_root, isolated_config_dir, temp_dir)
    try:
        session = window.session_manager.create_session(width=120, height=80)
        for idx in range(5):
            img = Image.new("RGB", (120, 80), color=(idx * 45, 110, 190))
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
        assert ev.playback is not None
        assert ev.playback.current_index == 0

        width = ev.timeline._canvas_width()
        x_start = canvas_x_from_ratio(200 / 1000, width, padding=ev.timeline.TRACK_PADDING)
        x_end = canvas_x_from_ratio(600 / 1000, width, padding=ev.timeline.TRACK_PADDING)

        # Shift+press em 200ms, solta Shift e arrasta ate 600ms, solta mouse
        ev.timeline._handle_shift_press(SimpleNamespace(x=x_start))  # type: ignore[arg-type]
        ev.timeline._handle_motion(SimpleNamespace(x=x_end))  # type: ignore[arg-type]
        ev.timeline._handle_release(SimpleNamespace(x=x_end))  # type: ignore[arg-type]

        # Nao fez seek; atualizou selecao na EditorView e limpou ancora
        assert ev.playback.current_index == 0
        assert ev.timeline._sel_anchor_ratio is None
        assert ev._cut_sel_start_ms == 200
        assert ev._cut_sel_end_ms == 600
        assert "00:00.2" in ev._selection_lbl.cget("text")
        assert "00:00.6" in ev._selection_lbl.cget("text")

        # Remover trecho selecionado omite quadros 2 e 3 ([200, 600))
        assert ev.remove_selected_segment() is True
        assert [f.index for f in ev.playback.frames] == [1, 4, 5]
    finally:
        window.close()
    assert list(temp_dir.glob(f"{SESSION_DIR_PREFIX}*")) == []
