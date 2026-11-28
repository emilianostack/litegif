"""Testes unitarios de RecordingController, CaptureWorker e limpeza (H-002 T2 e T4)."""

from __future__ import annotations

import threading
import time
from pathlib import Path

from PIL import Image

from litegif.core.capture import RecordingController
from litegif.core.errors import LiteGifError
from litegif.core.models import CaptureMode, CaptureTarget, RecordingSession, RecordingState, Region
from litegif.core.session import SESSION_DIR_PREFIX, SessionManager
from litegif.platform.contracts import MonitorInfo


class _FakeCapturer:
    def __init__(self, *, fail_after: int | None = None) -> None:
        self.grab_count = 0
        self._fail_after = fail_after
        self.frame_captured = threading.Event()

    def list_monitors(self) -> list[MonitorInfo]:
        return [MonitorInfo(1, "Monitor 1", Region(0, 0, 800, 600), is_primary=True)]

    def grab(self, region: Region) -> Image.Image:
        self.grab_count += 1
        if self._fail_after is not None and self.grab_count > self._fail_after:
            raise LiteGifError("error.capture.failed", reason="display lost")
        img = Image.new("RGB", (region.width, region.height), color=(self.grab_count % 255, 40, 80))
        if self.grab_count >= 2:
            self.frame_captured.set()
        return img


def _target() -> CaptureTarget:
    return CaptureTarget(mode=CaptureMode.AREA, region=Region(10, 20, 64, 48), label="64x48")


def test_countdown_3s_records_frames_locally_and_stops_for_editor(tmp_path: Path) -> None:
    capturer = _FakeCapturer()
    manager = SessionManager(base_temp_dir=tmp_path)
    ticks: list[int] = []
    elapsed_events: list[int] = []
    states: list[RecordingState] = []
    finished_sessions: list[RecordingSession] = []
    done_event = threading.Event()

    def _on_finished(session: RecordingSession) -> None:
        finished_sessions.append(session)
        done_event.set()

    controller = RecordingController(
        screen_capturer=capturer,
        session_manager=manager,
        fps=30,
        countdown_seconds=3,
        countdown_step_seconds=0.01,
        on_state_changed=states.append,
        on_countdown_tick=ticks.append,
        on_elapsed_changed=elapsed_events.append,
        on_finished=_on_finished,
    )

    controller.start(_target())
    assert capturer.frame_captured.wait(timeout=3.0), "Nenhum quadro capturado a tempo"

    session = controller.stop()
    assert done_event.wait(timeout=2.0)
    assert ticks == [3, 2, 1]
    assert RecordingState.COUNTDOWN in states
    assert RecordingState.RECORDING in states
    assert states[-1] == RecordingState.IDLE
    assert elapsed_events
    assert session is not None
    assert finished_sessions == [session]
    assert session.frame_count >= 2
    assert session.manifest_path.is_file()
    for frame in session.frames:
        assert session.frame_path(frame).is_file()

    # Limpeza apos descartar/encerrar deixa zero arquivos orfaos
    controller.shutdown()
    assert list(tmp_path.glob(f"{SESSION_DIR_PREFIX}*")) == []


def test_cancel_during_countdown_leaves_zero_temp_files(tmp_path: Path) -> None:
    capturer = _FakeCapturer()
    manager = SessionManager(base_temp_dir=tmp_path)
    first_tick = threading.Event()
    cancelled_event = threading.Event()
    ticks: list[int] = []

    def _on_tick(sec: int) -> None:
        ticks.append(sec)
        first_tick.set()

    controller = RecordingController(
        screen_capturer=capturer,
        session_manager=manager,
        fps=15,
        countdown_seconds=3,
        countdown_step_seconds=0.5,
        on_countdown_tick=_on_tick,
        on_cancelled=cancelled_event.set,
    )

    controller.start(_target())
    assert first_tick.wait(timeout=2.0)
    assert controller.state == RecordingState.COUNTDOWN

    controller.cancel()
    assert cancelled_event.wait(timeout=2.0)
    assert controller.state == RecordingState.IDLE
    assert ticks == [3]
    assert capturer.grab_count == 0
    assert list(tmp_path.glob(f"{SESSION_DIR_PREFIX}*")) == []


def test_cancel_during_recording_deletes_temp_session_and_returns_idle(tmp_path: Path) -> None:
    capturer = _FakeCapturer()
    manager = SessionManager(base_temp_dir=tmp_path)
    cancelled_event = threading.Event()
    finished: list[RecordingSession] = []

    controller = RecordingController(
        screen_capturer=capturer,
        session_manager=manager,
        fps=30,
        countdown_seconds=0,
        on_finished=finished.append,
        on_cancelled=cancelled_event.set,
    )

    controller.start(_target())
    assert capturer.frame_captured.wait(timeout=3.0)
    assert len(list(tmp_path.glob(f"{SESSION_DIR_PREFIX}*"))) == 1

    controller.cancel()
    assert cancelled_event.wait(timeout=2.0)
    assert controller.state == RecordingState.IDLE
    assert finished == []
    assert list(tmp_path.glob(f"{SESSION_DIR_PREFIX}*")) == []


def test_disk_or_capture_error_cleans_up_session_and_reports_error(tmp_path: Path) -> None:
    capturer = _FakeCapturer(fail_after=1)
    manager = SessionManager(base_temp_dir=tmp_path)
    errors: list[LiteGifError] = []
    err_event = threading.Event()

    def _on_error(err: LiteGifError) -> None:
        errors.append(err)
        err_event.set()

    controller = RecordingController(
        screen_capturer=capturer,
        session_manager=manager,
        fps=60,
        countdown_seconds=0,
        on_error=_on_error,
    )

    controller.start(_target())
    assert err_event.wait(timeout=3.0)
    # Aguarda retorno ao estado IDLE
    deadline = time.monotonic() + 2.0
    while controller.state != RecordingState.IDLE and time.monotonic() < deadline:
        time.sleep(0.01)

    assert controller.state == RecordingState.IDLE
    assert len(errors) == 1
    assert errors[0].code == "error.capture.failed"
    assert list(tmp_path.glob(f"{SESSION_DIR_PREFIX}*")) == []


def test_format_elapsed_ms_and_recording_bar_retranslate(tk_root: object) -> None:
    import tkinter as tk
    from tkinter import ttk

    from litegif.core.i18n import I18nService
    from litegif.ui.widgets import RecordingBar, format_elapsed_ms

    assert format_elapsed_ms(0) == "00:00"
    assert format_elapsed_ms(5900) == "00:05"
    assert format_elapsed_ms(65000) == "01:05"

    host = tk.Toplevel(tk_root)  # type: ignore[arg-type]
    host.withdraw()
    try:
        frame = ttk.Frame(host)
        i18n = I18nService(initial_language="pt-BR")
        bar = RecordingBar(frame, i18n=i18n, on_stop=lambda: None, on_cancel=lambda: None)

        bar.show_countdown(3)
        assert bar._indicator_lbl.cget("text") == "Iniciando em 3..."
        assert bar._stop_btn.instate(["disabled"])
        assert not bar._cancel_btn.instate(["disabled"])

        i18n.set_language("en")
        bar.retranslate()
        assert bar._indicator_lbl.cget("text") == "Starting in 3..."
        assert bar._stop_btn.cget("text") == "Stop"
        assert bar._cancel_btn.cget("text") == "Cancel"

        bar.show_recording(12_400)
        assert "Recording" in bar._indicator_lbl.cget("text")
        assert "00:12" in bar._elapsed_lbl.cget("text")
        assert not bar._stop_btn.instate(["disabled"])
    finally:
        host.destroy()


def test_ui_recording_stop_transitions_to_editor_and_close_cleans_temp(
    tk_root: object,
    isolated_config_dir: Path,
    tmp_path: Path,
) -> None:
    import tkinter as tk
    from typing import cast

    from litegif.app import create_app_context
    from litegif.core.capture import CaptureTargetService
    from litegif.platform.contracts import PermissionStatus, WindowInfo
    from litegif.ui.main_window import MainWindow

    class _PermOk:
        def check_screen_recording(self) -> PermissionStatus:
            return PermissionStatus(granted=True, message_key="")

    class _NoWins:
        def list_windows(self) -> list[WindowInfo]:
            return []

    capturer = _FakeCapturer()
    ctx = create_app_context(
        isolated_config_dir,
        system_locale="pt_BR",
        temp_dir=tmp_path,
        cleanup_orphans=True,
    )
    service = CaptureTargetService(
        screen_capturer=capturer,
        window_provider=_NoWins(),
        permission_checker=_PermOk(),
    )
    controller = RecordingController(
        screen_capturer=capturer,
        session_manager=ctx.session_manager,
        fps=30,
        countdown_seconds=3,
        countdown_step_seconds=0.01,
    )

    host = tk.Toplevel(tk_root)  # type: ignore[arg-type]
    host.withdraw()
    window = MainWindow(
        root=cast(tk.Tk, host),
        i18n=ctx.i18n,
        settings_store=ctx.settings_store,
        settings=ctx.settings,
        capture_service=service,
        session_manager=ctx.session_manager,
        recording_controller=controller,
    )
    try:
        window.capture_view.apply_selected_area(Region(0, 0, 64, 48))
        target = window.capture_view.start_recording()
        assert target is not None
        assert capturer.frame_captured.wait(timeout=3.0)
        window.capture_view.drain_ui_events()
        assert "Gravando" in window.capture_view.recording_bar._indicator_lbl.cget("text")
        host.update()

        session = window.capture_view.stop_recording()
        assert session is not None
        host.update()

        assert window.is_editor_visible
        assert window.active_recording_session is session
        assert "quadros" in window._editor_summary_lbl.cget("text")

        window.select_language("en")
        host.update()
        assert "frames" in window._editor_summary_lbl.cget("text")
        assert window._editor_discard_btn.cget("text") == "Discard"

        window.close()
        assert list(tmp_path.glob(f"{SESSION_DIR_PREFIX}*")) == []
    finally:
        if host.winfo_exists():
            host.destroy()


def test_ui_cancel_during_recording_returns_to_capture_without_orphans(
    tk_root: object,
    isolated_config_dir: Path,
    tmp_path: Path,
) -> None:
    import tkinter as tk
    from typing import cast

    from litegif.app import create_app_context
    from litegif.core.capture import CaptureTargetService
    from litegif.platform.contracts import PermissionStatus, WindowInfo
    from litegif.ui.main_window import MainWindow

    class _PermOk:
        def check_screen_recording(self) -> PermissionStatus:
            return PermissionStatus(granted=True, message_key="")

    class _NoWins:
        def list_windows(self) -> list[WindowInfo]:
            return []

    capturer = _FakeCapturer()
    ctx = create_app_context(isolated_config_dir, system_locale="pt_BR", temp_dir=tmp_path)
    service = CaptureTargetService(
        screen_capturer=capturer,
        window_provider=_NoWins(),
        permission_checker=_PermOk(),
    )
    controller = RecordingController(
        screen_capturer=capturer,
        session_manager=ctx.session_manager,
        fps=30,
        countdown_seconds=0,
    )

    host = tk.Toplevel(tk_root)  # type: ignore[arg-type]
    host.withdraw()
    window = MainWindow(
        root=cast(tk.Tk, host),
        i18n=ctx.i18n,
        settings_store=ctx.settings_store,
        settings=ctx.settings,
        capture_service=service,
        session_manager=ctx.session_manager,
        recording_controller=controller,
    )
    try:
        window.capture_view.apply_selected_area(Region(0, 0, 64, 48))
        window.capture_view.start_recording()
        assert capturer.frame_captured.wait(timeout=3.0)
        window.capture_view.drain_ui_events()
        host.update()

        window.capture_view.cancel_recording()
        host.update()

        assert not window.is_editor_visible
        assert window.active_recording_session is None
        assert "cancelada" in window._status_lbl.cget("text").lower()
        assert not window.capture_view.recording_bar.winfo_manager()
        assert not window.capture_view._record_btn.instate(["disabled"])
        assert list(tmp_path.glob(f"{SESSION_DIR_PREFIX}*")) == []
    finally:
        if host.winfo_exists():
            host.destroy()


def test_ui_worker_error_drains_via_poll_tick_hides_bar_and_reenables_controls(
    tk_root: object,
    isolated_config_dir: Path,
    tmp_path: Path,
) -> None:
    """Bloqueantes 1 e 2: erro da worker drenado por _poll_tick com janela oculta."""
    import tkinter as tk
    from typing import cast

    from litegif.app import create_app_context
    from litegif.core.capture import CaptureTargetService
    from litegif.platform.contracts import PermissionStatus, WindowInfo
    from litegif.ui.main_window import MainWindow

    class _PermOk:
        def check_screen_recording(self) -> PermissionStatus:
            return PermissionStatus(granted=True, message_key="")

    class _NoWins:
        def list_windows(self) -> list[WindowInfo]:
            return []

    capturer = _FakeCapturer(fail_after=1)
    ctx = create_app_context(isolated_config_dir, system_locale="pt_BR", temp_dir=tmp_path)
    service = CaptureTargetService(
        screen_capturer=capturer,
        window_provider=_NoWins(),
        permission_checker=_PermOk(),
    )
    controller = RecordingController(
        screen_capturer=capturer,
        session_manager=ctx.session_manager,
        fps=60,
        countdown_seconds=0,
    )

    host = tk.Toplevel(tk_root)  # type: ignore[arg-type]
    host.withdraw()
    window = MainWindow(
        root=cast(tk.Tk, host),
        i18n=ctx.i18n,
        settings_store=ctx.settings_store,
        settings=ctx.settings,
        capture_service=service,
        session_manager=ctx.session_manager,
        recording_controller=controller,
    )
    try:
        cv = window.capture_view
        cv.apply_selected_area(Region(0, 0, 64, 48))
        cv.start_recording()
        assert cv.recording_bar.winfo_manager() == "pack"
        assert cv.recording_bar.state == RecordingState.RECORDING

        # Aguarda a worker thread falhar e voltar para IDLE antes de executar _poll_tick
        deadline = time.monotonic() + 3.0
        while controller.state != RecordingState.IDLE and time.monotonic() < deadline:
            time.sleep(0.01)
        assert controller.state == RecordingState.IDLE

        # Simula um unico _poll_tick quando o controller ja esta IDLE: deve drenar o erro!
        cv._poll_tick()
        host.update()

        assert "display lost" in window._error_lbl.cget("text")
        assert not cv.recording_bar.winfo_manager()
        assert not cv._record_btn.instate(["disabled"])
        assert list(tmp_path.glob(f"{SESSION_DIR_PREFIX}*")) == []
    finally:
        if host.winfo_exists():
            host.destroy()
