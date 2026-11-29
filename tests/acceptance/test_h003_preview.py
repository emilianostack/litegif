"""Testes de aceitacao da historia H-003 (RF-03, RNF-04 e RNF-06)."""

from __future__ import annotations

import gc
import json
import string
import threading
import tkinter as tk
from collections.abc import Iterator
from pathlib import Path
from typing import cast

import pytest
from PIL import Image

from litegif.app import create_app_context
from litegif.core.capture import CaptureTargetService, RecordingController
from litegif.core.i18n import SUPPORTED_LANGUAGES, locales_directory
from litegif.core.models import RecordingSession, Region
from litegif.core.playback import DEFAULT_CACHE_MAX_FRAMES
from litegif.core.session import SESSION_DIR_PREFIX, SessionManager
from litegif.platform.contracts import MonitorInfo, PermissionStatus, WindowInfo
from litegif.ui.main_window import MainWindow


@pytest.fixture(autouse=True)
def _collect_tk_vars_on_main_thread() -> Iterator[None]:
    """Garante coleta de tk.Variable na main thread antes/depois de testes com Tk/threads."""
    gc.collect()
    yield
    gc.collect()


class _StubCapturer:
    def __init__(self) -> None:
        self.calls = 0
        self.third_frame = threading.Event()
        self._palette = [(220, 40, 40), (40, 180, 40), (40, 80, 220)]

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
        color = self._palette[self.calls % len(self._palette)]
        self.calls += 1
        if self.calls >= 3:
            self.third_frame.set()
        return Image.new("RGB", (region.width, region.height), color=color)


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
    width: int = 160,
    height: int = 120,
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


def _build_editor_window(
    tk_root: tk.Tk,
    config_dir: Path,
    temp_dir: Path,
    *,
    confirm_discard=None,
    system_locale: str = "pt_BR",
) -> tuple[tk.Tk, MainWindow, _StubCapturer, SessionManager]:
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
    return host, window, cap, ctx.session_manager


def test_ct_h003_01_stop_recording_opens_editor_preview(
    isolated_config_dir: Path,
    tmp_path: Path,
    tk_root: tk.Tk,
) -> None:
    """CT-H-003-01 (CA-1): parar gravacao valida abre EditorView com preview, duracao e timeline."""
    temp_dir = tmp_path / "sessions"
    temp_dir.mkdir()
    _, window, cap, _ = _build_editor_window(tk_root, isolated_config_dir, temp_dir)
    try:
        window.capture_view.apply_selected_area(Region(0, 0, 120, 90))
        window.capture_view.start_recording()
        assert cap.third_frame.wait(timeout=2.0)

        session = window.capture_view.stop_recording()
        assert session is not None
        assert window.is_editor_visible
        ev = window.editor_view
        assert ev.session is session
        assert ev.playback is not None
        assert ev.playback.current_index == 0
        assert ev._photo_image is not None
        assert ev._canvas_image_id is not None
        assert ev.timeline.duration_ms == session.total_duration_ms
        assert f"1/{session.frame_count}" in ev._frame_lbl.cget("text")
        assert " / " in ev._time_lbl.cget("text")
        assert "120 x 90 px" in ev._summary_lbl.cget("text")
    finally:
        window.close()
    assert _leftover_session_dirs(temp_dir) == []


def test_ct_h003_02_play_loop_and_pause(
    isolated_config_dir: Path,
    tmp_path: Path,
    tk_root: tk.Tk,
) -> None:
    """CT-H-003-02 (CA-2): Reproduzir avanca quadros com loop e Pausar cancela o timer."""
    temp_dir = tmp_path / "sessions"
    temp_dir.mkdir()
    _, window, _, sm = _build_editor_window(tk_root, isolated_config_dir, temp_dir)
    colors = [(255, 0, 0), (0, 255, 0), (0, 0, 255)]
    try:
        session = _create_colored_session(sm, colors)
        window.open_editor_for_session(session)
        ev = window.editor_view
        assert ev.playback is not None

        assert ev.toggle_playback() is True
        assert ev.playback.is_playing is True
        assert ev._play_after_id is not None
        assert ev._play_pause_btn.cget("text") == "Pausar"

        # Avanca 0 -> 1 -> 2 -> 0 (loop).
        ev._on_playback_tick()
        assert ev.playback.current_index == 1
        assert ev._last_rendered_index == 1
        ev._on_playback_tick()
        assert ev.playback.current_index == 2
        assert ev._last_rendered_index == 2
        ev._on_playback_tick()
        assert ev.playback.current_index == 0
        assert ev._last_rendered_index == 0
        assert ev.playback.is_playing is True
        assert ev._play_after_id is not None

        # Pausar congela no quadro atual e cancela timer.
        assert ev.toggle_playback() is False
        assert ev.playback.is_playing is False
        assert ev._play_after_id is None
        assert ev.playback.current_index == 0
        assert ev._play_pause_btn.cget("text") == "Reproduzir"
    finally:
        window.close()
    assert _leftover_session_dirs(temp_dir) == []


def test_ct_h003_03_timeline_seek_start_middle_end(
    isolated_config_dir: Path,
    tmp_path: Path,
    tk_root: tk.Tk,
) -> None:
    """CT-H-003-03 (CA-2): arrastar cursor na linha do tempo acompanha exatamente o instante."""
    temp_dir = tmp_path / "sessions"
    temp_dir.mkdir()
    _, window, _, sm = _build_editor_window(tk_root, isolated_config_dir, temp_dir)
    colors = [
        (255, 0, 0),
        (0, 255, 0),
        (0, 0, 255),
        (255, 255, 0),
        (255, 0, 255),
    ]
    try:
        session = _create_colored_session(sm, colors, step_ms=200)
        window.open_editor_for_session(session)
        ev = window.editor_view
        assert ev.playback is not None

        # Inicia reproducao e faz seek no meio: deve pausar e mostrar o quadro exato.
        ev.play()
        assert ev.playback.is_playing is True
        width = max(int(ev.timeline.winfo_width()), int(ev.timeline.winfo_reqwidth()), 100)
        ev.timeline.seek_at_x(width / 2)
        assert ev.playback.is_playing is False
        assert ev._play_after_id is None
        assert ev.playback.current_index == 2
        img_mid = ev.playback.get_current_image()
        assert img_mid is not None and img_mid.getpixel((5, 5)) == (0, 0, 255)
        assert ev._frame_lbl.cget("text") == "Quadro 3/5"

        # Seek no extremo final (x alem da largura -> clamp 1.0 -> ultimo quadro).
        ev.timeline.seek_at_x(width + 500)
        assert ev.playback.current_index == 4
        img_end = ev.playback.get_current_image()
        assert img_end is not None and img_end.getpixel((5, 5)) == (255, 0, 255)
        assert ev._frame_lbl.cget("text") == "Quadro 5/5"

        # Seek no extremo inicial (x negativo -> clamp 0.0 -> primeiro quadro).
        ev.timeline.seek_at_x(-100)
        assert ev.playback.current_index == 0
        img_start = ev.playback.get_current_image()
        assert img_start is not None and img_start.getpixel((5, 5)) == (255, 0, 0)
        assert ev._frame_lbl.cget("text") == "Quadro 1/5"
    finally:
        window.close()
    assert _leftover_session_dirs(temp_dir) == []


def test_ct_h003_04_discard_confirmed_cleans_temp_and_returns(
    isolated_config_dir: Path,
    tmp_path: Path,
    tk_root: tk.Tk,
) -> None:
    """CT-H-003-04 (CA-3 / RNF-04): confirmar Descartar limpa temporarios e volta a captura."""
    temp_dir = tmp_path / "sessions"
    temp_dir.mkdir()
    dialogs: list[tuple[str, str]] = []

    def _confirm(title: str, msg: str) -> bool:
        dialogs.append((title, msg))
        return True

    _, window, _, sm = _build_editor_window(
        tk_root,
        isolated_config_dir,
        temp_dir,
        confirm_discard=_confirm,
    )
    try:
        session = _create_colored_session(sm, [(10, 20, 30), (40, 50, 60)])
        session_dir = session.session_dir
        window.open_editor_for_session(session)
        window.editor_view.play()
        assert session_dir.exists()

        assert window.editor_view.request_discard() is True
        assert len(dialogs) == 1
        assert dialogs[0][0] == "Descartar gravação"
        assert not session_dir.exists()
        assert _leftover_session_dirs(temp_dir) == []
        assert not window.is_editor_visible
        assert window.active_recording_session is None
        assert window.editor_view.playback is None
        assert window.editor_view._play_after_id is None
        assert window.capture_view.winfo_manager() == "pack"
        assert window._status_lbl.cget("text") == "Pronto para gravar"
    finally:
        window.close()


def test_ct_h003_05_discard_cancelled_preserves_session(
    isolated_config_dir: Path,
    tmp_path: Path,
    tk_root: tk.Tk,
) -> None:
    """CT-H-003-05 (CA-3): cancelar dialogo de Descartar mantem sessao e temporarios intactos."""
    temp_dir = tmp_path / "sessions"
    temp_dir.mkdir()
    _, window, _, sm = _build_editor_window(
        tk_root,
        isolated_config_dir,
        temp_dir,
        confirm_discard=lambda _t, _m: False,
    )
    try:
        session = _create_colored_session(sm, [(100, 10, 10), (10, 100, 10), (10, 10, 100)])
        window.open_editor_for_session(session)
        window.editor_view.seek_ratio(0.5)
        idx_before = window.editor_view.playback.current_index  # type: ignore[union-attr]

        assert window.editor_view.request_discard() is False
        assert window.is_editor_visible
        assert window.active_recording_session is session
        assert session.session_dir.exists()
        assert window.editor_view.playback is not None
        assert window.editor_view.playback.current_index == idx_before
    finally:
        window.close()
    assert _leftover_session_dirs(temp_dir) == []


def test_ct_h003_06_single_frame_and_empty_session_limits(
    isolated_config_dir: Path,
    tmp_path: Path,
    tk_root: tk.Tk,
) -> None:
    """CT-H-003-06: limites de 1 quadro e 0 quadros funcionam sem travar."""
    temp_dir = tmp_path / "sessions"
    temp_dir.mkdir()
    _, window, _, sm = _build_editor_window(tk_root, isolated_config_dir, temp_dir)
    try:
        # 1 quadro.
        sess1 = _create_colored_session(sm, [(12, 34, 56)], step_ms=100)
        window.open_editor_for_session(sess1)
        ev = window.editor_view
        assert ev.playback is not None
        assert ev._frame_lbl.cget("text") == "Quadro 1/1"
        assert ev._time_lbl.cget("text") == "00:00.0 / 00:00.1"
        assert ev.play() is True
        ev._on_playback_tick()
        assert ev.playback.current_index == 0
        ev.seek_ratio(1.0)
        assert ev.playback.current_index == 0
        ev.pause()

        # 0 quadros (sessao vazia).
        sess0 = sm.create_session(width=100, height=80)
        window.open_editor_for_session(sess0)
        assert ev.play() is False
        assert "disabled" in ev._play_pause_btn.state()
        assert ev._time_lbl.cget("text") == "00:00.0 / 00:00.0"
        assert ev._photo_image is None
    finally:
        window.close()
    assert _leftover_session_dirs(temp_dir) == []


def test_ct_h003_07_resize_and_lru_cache_limit(
    isolated_config_dir: Path,
    tmp_path: Path,
    tk_root: tk.Tk,
) -> None:
    """CT-H-003-07 (RNF-04): redimensionamento redesenha quadro e cache respeita LRU de 30."""
    temp_dir = tmp_path / "sessions"
    temp_dir.mkdir()
    host, window, _, sm = _build_editor_window(tk_root, isolated_config_dir, temp_dir)
    try:
        colors = [(i * 5, 60, 120) for i in range(40)]
        sess40 = _create_colored_session(sm, colors, width=120, height=90, step_ms=50)
        window.open_editor_for_session(sess40)
        ev = window.editor_view
        assert ev.playback is not None

        # Percorre todos os 40 quadros: cache nunca ultrapassa DEFAULT_CACHE_MAX_FRAMES (30).
        for idx in range(40):
            ev.playback.seek_index(idx)
            ev.playback.get_current_image(max_size=(120, 90))
        assert ev.playback.frame_cache.size == DEFAULT_CACHE_MAX_FRAMES

        # Dispara evento de redimensionamento e valida renderizacao do quadro atual.
        ev.seek_ratio(0.5)
        expected_idx = ev.playback.current_index
        ev.preview_canvas.event_generate("<Configure>", width=640, height=360)
        host.update_idletasks()
        assert ev._photo_image is not None
        assert ev._last_rendered_index == expected_idx
    finally:
        window.close()
    assert _leftover_session_dirs(temp_dir) == []


def test_ct_h003_08_window_close_cancels_timers_and_cleans_temp(
    isolated_config_dir: Path,
    tmp_path: Path,
    tk_root: tk.Tk,
) -> None:
    """CT-H-003-08 (RNF-04): fechar janela com reproducao ativa cancela timers e limpa disco."""
    temp_dir = tmp_path / "sessions"
    temp_dir.mkdir()
    _, window, _, sm = _build_editor_window(tk_root, isolated_config_dir, temp_dir)
    session = _create_colored_session(sm, [(200, 0, 0), (0, 200, 0), (0, 0, 200)])
    window.open_editor_for_session(session)
    ev = window.editor_view
    ev.play()
    assert ev._play_after_id is not None
    assert len(_leftover_session_dirs(temp_dir)) == 1

    window.close()
    window.cleanup()  # idempotente (simula atexit)

    assert ev._play_after_id is None
    assert ev.playback is None
    assert window.active_recording_session is None
    assert _leftover_session_dirs(temp_dir) == []


def test_ct_h003_09_live_language_switch_in_editor(
    isolated_config_dir: Path,
    tmp_path: Path,
    tk_root: tk.Tk,
) -> None:
    """CT-H-003-09 (RF-08 / RNF-06): troca PT-BR/EN atualiza toda a EditorView e dialogo."""
    temp_dir = tmp_path / "sessions"
    temp_dir.mkdir()
    seen_dialogs: list[tuple[str, str]] = []

    def _capture_dialog(title: str, msg: str) -> bool:
        seen_dialogs.append((title, msg))
        return False

    host, window, _, sm = _build_editor_window(
        tk_root,
        isolated_config_dir,
        temp_dir,
        confirm_discard=_capture_dialog,
        system_locale="pt_BR",
    )
    try:
        session = _create_colored_session(sm, [(10, 10, 10), (20, 20, 20)])
        window.open_editor_for_session(session)
        ev = window.editor_view
        ev.play()

        assert ev._title_lbl.cget("text") == "Gravação pronta para edição"
        assert ev._play_pause_btn.cget("text") == "Pausar"
        assert ev._frame_lbl.cget("text") == "Quadro 1/2"
        assert ev._discard_btn.cget("text") == "Descartar"

        # Troca ao vivo para English durante reproducao.
        window.select_language("English")
        host.update()

        assert ev._title_lbl.cget("text") == "Recording ready for editing"
        assert ev._play_pause_btn.cget("text") == "Pause"
        assert ev._frame_lbl.cget("text") == "Frame 1/2"
        assert ev._discard_btn.cget("text") == "Discard"

        ev.request_discard()
        assert seen_dialogs[-1][0] == "Discard recording"
        assert "Temporary files will be deleted" in seen_dialogs[-1][1]

        # Pausa e volta para Portugues (Brasil).
        ev.pause()
        window.select_language("Português (Brasil)")
        host.update()
        assert ev._play_pause_btn.cget("text") == "Reproduzir"
        assert ev._frame_lbl.cget("text") == "Quadro 1/2"
        assert ev._discard_btn.cget("text") == "Descartar"
    finally:
        window.close()
    assert _leftover_session_dirs(temp_dir) == []


def test_ct_h003_10_rnf06_editor_i18n_parity() -> None:
    """CT-H-003-10 (RNF-06): paridade 100% pt-BR/en nas chaves da tela de edicao."""
    loc_dir = locales_directory()
    catalogs = {
        lang: json.loads((loc_dir / f"{lang}.json").read_text(encoding="utf-8"))
        for lang in SUPPORTED_LANGUAGES
    }
    pt_br = catalogs["pt-BR"]
    en = catalogs["en"]

    assert set(pt_br.keys()) == set(en.keys())
    required_keys = {
        "editor.action.play",
        "editor.action.pause",
        "editor.action.discard",
        "editor.placeholder.title",
        "editor.placeholder.summary",
        "editor.discard.confirm_title",
        "editor.discard.confirm_message",
        "editor.preview.frame_info",
        "editor.preview.empty",
        "error.editor.frame_load_failed",
    }
    assert required_keys.issubset(pt_br.keys())
    for key in required_keys:
        assert pt_br[key].strip()
        assert en[key].strip()
        assert _placeholders(pt_br[key]) == _placeholders(en[key])


@pytest.mark.parametrize("mode", ["delete", "corrupt_bytes"])
def test_ct_b004_01_auto_pause_on_frame_load_failure_and_recover(
    isolated_config_dir: Path,
    tmp_path: Path,
    tk_root: tk.Tk,
    mode: str,
) -> None:
    """CT-B-004-01 (B-004): falha em PNG pausa reproducao, cancela timer e permite seguir."""
    temp_dir = tmp_path / "sessions"
    temp_dir.mkdir()
    host, window, _, sm = _build_editor_window(
        tk_root, isolated_config_dir, temp_dir, system_locale="pt_BR"
    )
    try:
        session = _create_colored_session(
            sm, [(200, 0, 0), (0, 200, 0), (0, 0, 200)], step_ms=200
        )
        window.open_editor_for_session(session)
        ev = window.editor_view
        assert ev.playback is not None

        assert ev.play() is True
        assert ev._play_after_id is not None

        bad_path = session.frame_path(session.frames[1])
        if mode == "delete":
            bad_path.unlink()
        else:
            bad_path.write_bytes(b"corrupted-png")

        ev._on_playback_tick()
        host.update()

        assert ev.playback.is_playing is False
        assert ev._play_after_id is None
        assert ev._play_pause_btn.cget("text") == "Reproduzir"
        assert window._error_key == "error.editor.frame_load_failed"

        # Seek para quadro valido renderiza normalmente mesmo apos a falha.
        ev.seek_ratio(1.0)
        assert ev.playback.current_index == 2
        assert ev._photo_image is not None
    finally:
        window.close()
    assert _leftover_session_dirs(temp_dir) == []
