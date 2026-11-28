"""Testes de aceitacao da historia H-002 (RF-02, RNF-02, RNF-04 e RNF-06)."""

from __future__ import annotations

import gc
import json
import socket
import string
import threading
import time
import tkinter as tk
from collections.abc import Iterator
from pathlib import Path
from typing import cast

import pytest
from PIL import Image

from litegif.app import create_app_context
from litegif.core.capture import CaptureTargetService, RecordingController
from litegif.core.errors import LiteGifError
from litegif.core.i18n import SUPPORTED_LANGUAGES, locales_directory
from litegif.core.models import CaptureMode, CaptureTarget, RecordingState, Region
from litegif.core.session import SESSION_DIR_PREFIX, SessionManager
from litegif.platform.contracts import MonitorInfo, PermissionStatus, WindowInfo
from litegif.ui.main_window import MainWindow


@pytest.fixture(autouse=True)
def _collect_tk_vars_on_main_thread() -> Iterator[None]:
    """Garante coleta de tk.Variable na main thread antes de iniciar worker threads."""
    gc.collect()
    yield
    gc.collect()


class _StubCapturer:
    def __init__(
        self,
        *,
        fail_on_call: int | None = None,
        fail_exc: Exception | None = None,
    ) -> None:
        self.calls = 0
        self.fail_on_call = fail_on_call
        self.fail_exc = fail_exc
        self.first_frame = threading.Event()
        self.third_frame = threading.Event()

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
        self.calls += 1
        if self.fail_on_call is not None and self.calls >= self.fail_on_call:
            assert self.fail_exc is not None
            raise self.fail_exc
        if self.calls == 1:
            self.first_frame.set()
        if self.calls >= 3:
            self.third_frame.set()
        return Image.new("RGB", (region.width, region.height), color=(self.calls % 255, 80, 140))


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


def _build_recording_window(
    tk_root: tk.Tk,
    config_dir: Path,
    temp_dir: Path,
    *,
    capturer: _StubCapturer | None = None,
    fps: int = 30,
    countdown_seconds: int = 3,
    countdown_step_seconds: float = 0.02,
    clock=time.monotonic,
    system_locale: str = "pt_BR",
) -> tuple[tk.Tk, MainWindow, _StubCapturer, SessionManager, RecordingController]:
    cap = capturer or _StubCapturer()
    ctx = create_app_context(config_dir, system_locale=system_locale, temp_dir=temp_dir)
    service = CaptureTargetService(
        screen_capturer=cap,
        window_provider=_StubWindowProvider(),
        permission_checker=_StubPermissionChecker(),
    )
    controller = RecordingController(
        screen_capturer=cap,
        session_manager=ctx.session_manager,
        fps=fps,
        countdown_seconds=countdown_seconds,
        countdown_step_seconds=countdown_step_seconds,
        clock=clock,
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
    )
    return host, window, cap, ctx.session_manager, controller


def test_ct_h002_01_countdown_and_offline_local_capture(
    isolated_config_dir: Path,
    tmp_path: Path,
    monkeypatch: pytest.MonkeyPatch,
) -> None:
    """CT-H-002-01 (CA-1 / RF-02 / RNF-02): contagem 3..2..1 e gravacao 100% offline."""

    def _forbid_network(*_args: object, **_kwargs: object) -> None:
        raise AssertionError("Chamada de rede nao permitida (RNF-02)")

    monkeypatch.setattr(socket, "create_connection", _forbid_network)

    temp_dir = tmp_path / "sessions"
    temp_dir.mkdir()
    ctx = create_app_context(isolated_config_dir, system_locale="pt_BR", temp_dir=temp_dir)
    cap = _StubCapturer()
    ticks: list[int] = []
    controller = RecordingController(
        screen_capturer=cap,
        session_manager=ctx.session_manager,
        fps=30,
        countdown_seconds=3,
        countdown_step_seconds=0.02,
        on_countdown_tick=ticks.append,
    )
    target = CaptureTarget(mode=CaptureMode.AREA, region=Region(10, 20, 64, 48))
    controller.start(target)
    assert cap.third_frame.wait(timeout=2.0)

    session = controller.stop()
    assert session is not None
    assert ticks == [3, 2, 1]
    assert session.frame_count >= 3
    assert session.session_dir.name.startswith(SESSION_DIR_PREFIX)
    assert session.manifest_path.exists()
    manifest = json.loads(session.manifest_path.read_text(encoding="utf-8"))
    assert len(manifest["frames"]) == session.frame_count
    assert session.frame_path(session.frames[0]).exists()

    controller.discard_session(session)
    assert _leftover_session_dirs(temp_dir) == []


def test_ct_h002_02_active_indicator_elapsed_and_controls(
    isolated_config_dir: Path,
    tmp_path: Path,
    tk_root: tk.Tk,
) -> None:
    """CT-H-002-02 (CA-2): barra exibe indicador ativo, tempo decorrido e Parar/Cancelar."""
    temp_dir = tmp_path / "sessions"
    temp_dir.mkdir()

    # Relogio simulado avancando 1.1s por leitura para validar MM:SS evoluindo.
    clock_now = [0.0]

    def _stepping_clock() -> float:
        val = clock_now[0]
        clock_now[0] += 1.1
        return val

    host, window, cap, _, _ = _build_recording_window(
        tk_root,
        isolated_config_dir,
        temp_dir,
        fps=30,
        countdown_seconds=0,
        countdown_step_seconds=0.0,
        clock=_stepping_clock,
    )
    try:
        cv = window.capture_view
        cv.apply_selected_area(Region(0, 0, 80, 60))
        cv.start_recording()
        assert cap.third_frame.wait(timeout=2.0)
        cv.drain_ui_events()

        bar = cv.recording_bar
        assert bar.winfo_manager() == "pack"
        assert bar.state == RecordingState.RECORDING
        assert "Gravando" in bar._indicator_lbl.cget("text")
        elapsed_text = bar._elapsed_lbl.cget("text")
        assert elapsed_text.startswith("Tempo: ")
        assert elapsed_text != "Tempo: 00:00"
        assert "disabled" not in bar._stop_btn.state()
        assert "disabled" not in bar._cancel_btn.state()
        assert "disabled" in cv._record_btn.state()

        cv.cancel_recording()
        assert _leftover_session_dirs(temp_dir) == []
    finally:
        window.close()


def test_ct_h002_03_stop_transitions_immediately_to_editor(
    isolated_config_dir: Path,
    tmp_path: Path,
    tk_root: tk.Tk,
) -> None:
    """CT-H-002-03 (CA-3): clicar em Parar encerra e abre tela de edicao com a sessao."""
    temp_dir = tmp_path / "sessions"
    temp_dir.mkdir()
    host, window, cap, _, controller = _build_recording_window(
        tk_root,
        isolated_config_dir,
        temp_dir,
        countdown_seconds=3,
        countdown_step_seconds=0.01,
    )
    try:
        cv = window.capture_view
        cv.apply_selected_area(Region(0, 0, 96, 64))
        cv.start_recording()
        assert cap.third_frame.wait(timeout=2.0)

        session = cv.stop_recording()
        assert session is not None
        assert controller.state == RecordingState.IDLE
        assert window.is_editor_visible
        assert window.active_recording_session is session
        assert cv.winfo_manager() == ""
        assert window._editor_title_lbl.cget("text") == "Gravação pronta para edição"
        assert "96 x 64 px" in window._editor_summary_lbl.cget("text")
        assert session.manifest_path.exists()
    finally:
        window.close()
    assert _leftover_session_dirs(temp_dir) == []


def test_ct_h002_04_cancel_during_countdown_cleans_up(
    isolated_config_dir: Path,
    tmp_path: Path,
    tk_root: tk.Tk,
) -> None:
    """CT-H-002-04 (CA-4 / RNF-04): cancelar na contagem volta ao inicio sem temporarios."""
    temp_dir = tmp_path / "sessions"
    temp_dir.mkdir()
    host, window, cap, _, controller = _build_recording_window(
        tk_root,
        isolated_config_dir,
        temp_dir,
        countdown_seconds=3,
        countdown_step_seconds=0.25,
    )
    try:
        cv = window.capture_view
        cv.apply_selected_area(Region(0, 0, 80, 60))
        cv.start_recording()
        assert cv.recording_bar.state == RecordingState.COUNTDOWN
        assert "disabled" in cv.recording_bar._stop_btn.state()
        assert "disabled" not in cv.recording_bar._cancel_btn.state()
        time.sleep(0.05)

        cv.cancel_recording()
        assert controller.state == RecordingState.IDLE
        assert cap.calls == 0
        assert not window.is_editor_visible
        assert cv.recording_bar.winfo_manager() == ""
        assert "disabled" not in cv._record_btn.state()
        assert window._status_lbl.cget("text") == "Gravação cancelada"
        assert _leftover_session_dirs(temp_dir) == []
    finally:
        window.close()


def test_ct_h002_05_cancel_during_recording_removes_temp_files(
    isolated_config_dir: Path,
    tmp_path: Path,
    tk_root: tk.Tk,
) -> None:
    """CT-H-002-05 (CA-4 / RNF-04): cancelar durante gravacao apaga pasta temporaria."""
    temp_dir = tmp_path / "sessions"
    temp_dir.mkdir()
    host, window, cap, _, controller = _build_recording_window(
        tk_root,
        isolated_config_dir,
        temp_dir,
        countdown_seconds=0,
        countdown_step_seconds=0.0,
    )
    try:
        cv = window.capture_view
        cv.apply_selected_area(Region(0, 0, 80, 60))
        cv.start_recording()
        assert cap.third_frame.wait(timeout=2.0)
        assert len(_leftover_session_dirs(temp_dir)) == 1

        cv.cancel_recording()
        assert controller.state == RecordingState.IDLE
        assert not window.is_editor_visible
        assert cv.recording_bar.winfo_manager() == ""
        assert "disabled" not in cv._record_btn.state()
        assert window._status_lbl.cget("text") == "Gravação cancelada"
        assert _leftover_session_dirs(temp_dir) == []
    finally:
        window.close()


def test_ct_h002_06_rnf04_zero_orphans_discard_close_and_startup(
    isolated_config_dir: Path,
    tmp_path: Path,
    tk_root: tk.Tk,
) -> None:
    """CT-H-002-06 (RNF-04): limpeza em Descartar, fechar janela e abertura com orfas."""
    temp_dir = tmp_path / "sessions"
    temp_dir.mkdir()
    orphan_dir = temp_dir / f"{SESSION_DIR_PREFIX}orphan999"
    orphan_dir.mkdir()
    other_dir = temp_dir / "other-unrelated-dir"
    other_dir.mkdir()
    outside_dir = tmp_path / "outside" / f"{SESSION_DIR_PREFIX}foreign"
    outside_dir.mkdir(parents=True)

    # 1. Abertura limpa pastas orfas e preserva pastas de terceiros e externas.
    ctx_boot = create_app_context(
        isolated_config_dir,
        system_locale="pt_BR",
        temp_dir=temp_dir,
        cleanup_orphans=True,
    )
    assert not orphan_dir.exists()
    assert other_dir.exists()
    assert ctx_boot.session_manager.cleanup_session(outside_dir) is False
    assert outside_dir.exists()

    # 2. Descartar na tela de edicao apaga temporarios e volta para captura.
    host1, win1, cap1, _, _ = _build_recording_window(
        tk_root,
        isolated_config_dir,
        temp_dir,
        countdown_seconds=0,
        countdown_step_seconds=0.0,
    )
    try:
        win1.capture_view.apply_selected_area(Region(0, 0, 64, 48))
        win1.capture_view.start_recording()
        assert cap1.first_frame.wait(timeout=2.0)
        win1.capture_view.stop_recording()
        assert win1.is_editor_visible
        assert len(_leftover_session_dirs(temp_dir)) == 1

        win1.discard_current_session()
        assert not win1.is_editor_visible
        assert win1.capture_view.winfo_manager() == "pack"
        assert _leftover_session_dirs(temp_dir) == []
    finally:
        win1.close()

    # 3. Fechar janela durante gravacao ativa encerra thread e remove temporarios.
    host2, win2, cap2, _, _ = _build_recording_window(
        tk_root,
        isolated_config_dir,
        temp_dir,
        countdown_seconds=0,
        countdown_step_seconds=0.0,
    )
    win2.capture_view.apply_selected_area(Region(0, 0, 64, 48))
    win2.capture_view.start_recording()
    assert cap2.first_frame.wait(timeout=2.0)
    win2.close()
    win2.cleanup()  # idempotente (simula atexit apos WM_DELETE_WINDOW)
    assert _leftover_session_dirs(temp_dir) == []


@pytest.mark.parametrize(
    ("scenario", "expected_fragment"),
    [
        ("disk", "Não foi possível gravar os quadros temporários em disco"),
        ("capture", "Não foi possível capturar a tela"),
    ],
)
def test_ct_h002_07_disk_and_capture_errors_no_crash_and_cleanup(
    isolated_config_dir: Path,
    tmp_path: Path,
    tk_root: tk.Tk,
    scenario: str,
    expected_fragment: str,
) -> None:
    """CT-H-002-07 (RNF-04 / RNF-05): erro de disco ou captura nao trava e limpa temporarios."""
    temp_dir = tmp_path / f"sessions_{scenario}"
    temp_dir.mkdir()
    cap = (
        _StubCapturer(
            fail_on_call=2,
            fail_exc=LiteGifError("error.capture.failed", reason="BitBlt falhou"),
        )
        if scenario == "capture"
        else _StubCapturer()
    )
    host, window, _, sm, controller = _build_recording_window(
        tk_root,
        isolated_config_dir,
        temp_dir,
        capturer=cap,
        countdown_seconds=0,
        countdown_step_seconds=0.0,
    )
    if scenario == "disk":
        orig_add = sm.add_frame
        add_calls = [0]

        def _fail_second_frame(session, image, timestamp_ms, duration_ms=67):
            add_calls[0] += 1
            if add_calls[0] == 2:
                raise OSError("No space left on device")
            return orig_add(session, image, timestamp_ms, duration_ms)

        sm.add_frame = _fail_second_frame  # type: ignore[method-assign]

    try:
        cv = window.capture_view
        cv.apply_selected_area(Region(0, 0, 64, 48))
        cv.start_recording()

        deadline = time.monotonic() + 2.0
        while time.monotonic() < deadline:
            cv.drain_ui_events()
            host.update()
            if controller.state == RecordingState.IDLE and window._error_lbl.cget("text"):
                break
            time.sleep(0.02)

        assert controller.state == RecordingState.IDLE
        assert expected_fragment in window._error_lbl.cget("text")
        assert cv.recording_bar.winfo_manager() == ""
        assert "disabled" not in cv._record_btn.state()
        assert not window.is_editor_visible
        assert _leftover_session_dirs(temp_dir) == []
    finally:
        window.close()


def test_ct_h002_08_duplicate_start_and_stop_during_countdown(
    isolated_config_dir: Path,
    tmp_path: Path,
) -> None:
    """CT-H-002-08: clique duplo em Gravar e ignorado e stop() na contagem cancela limpo."""
    temp_dir = tmp_path / "sessions"
    temp_dir.mkdir()
    ctx = create_app_context(isolated_config_dir, system_locale="pt_BR", temp_dir=temp_dir)
    cap = _StubCapturer()
    cancelled = threading.Event()
    controller = RecordingController(
        screen_capturer=cap,
        session_manager=ctx.session_manager,
        fps=20,
        countdown_seconds=3,
        countdown_step_seconds=0.2,
        on_cancelled=cancelled.set,
    )
    target = CaptureTarget(mode=CaptureMode.AREA, region=Region(0, 0, 64, 48))
    controller.start(target)
    controller.start(target)  # segunda chamada simultanea deve ser no-op
    time.sleep(0.04)

    res = controller.stop()
    assert res is None
    assert cancelled.wait(timeout=2.0)
    assert controller.state == RecordingState.IDLE
    assert cap.calls == 0
    assert _leftover_session_dirs(temp_dir) == []


def test_ct_h002_09_live_language_switch_recording_and_editor(
    isolated_config_dir: Path,
    tmp_path: Path,
    tk_root: tk.Tk,
) -> None:
    """CT-H-002-09 (RF-08 / RNF-06): troca PT-BR/EN retraduz RecordingBar e tela de edicao."""
    temp_dir = tmp_path / "sessions"
    temp_dir.mkdir()
    host, window, cap, _, _ = _build_recording_window(
        tk_root,
        isolated_config_dir,
        temp_dir,
        countdown_seconds=0,
        countdown_step_seconds=0.0,
        system_locale="pt_BR",
    )
    try:
        cv = window.capture_view
        cv.apply_selected_area(Region(0, 0, 80, 60))
        cv.start_recording()
        assert cap.first_frame.wait(timeout=2.0)
        cv.drain_ui_events()

        assert "Gravando" in cv.recording_bar._indicator_lbl.cget("text")
        assert cv.recording_bar._stop_btn.cget("text") == "Parar"
        assert cv.recording_bar._cancel_btn.cget("text") == "Cancelar"

        # Alterna para English com gravacao em andamento.
        window.select_language("English")
        host.update()
        assert "Recording" in cv.recording_bar._indicator_lbl.cget("text")
        assert cv.recording_bar._elapsed_lbl.cget("text").startswith("Elapsed: ")
        assert cv.recording_bar._stop_btn.cget("text") == "Stop"
        assert cv.recording_bar._cancel_btn.cget("text") == "Cancel"

        # Para e valida tela de edicao em EN, depois volta para PT-BR.
        cv.stop_recording()
        assert window.is_editor_visible
        assert window._editor_title_lbl.cget("text") == "Recording ready for editing"
        assert window._editor_discard_btn.cget("text") == "Discard"
        assert "frames" in window._editor_summary_lbl.cget("text")

        window.select_language("Português (Brasil)")
        host.update()
        assert window._editor_title_lbl.cget("text") == "Gravação pronta para edição"
        assert window._editor_discard_btn.cget("text") == "Descartar"
        assert "quadros" in window._editor_summary_lbl.cget("text")
    finally:
        window.close()
    assert _leftover_session_dirs(temp_dir) == []


def test_ct_h002_10_rnf06_recording_i18n_parity() -> None:
    """CT-H-002-10 (RNF-06): paridade 100% pt-BR/en nas chaves de gravacao e edicao."""
    loc_dir = locales_directory()
    catalogs = {
        lang: json.loads((loc_dir / f"{lang}.json").read_text(encoding="utf-8"))
        for lang in SUPPORTED_LANGUAGES
    }
    pt_br = catalogs["pt-BR"]
    en = catalogs["en"]

    assert set(pt_br.keys()) == set(en.keys())
    required_keys = {
        "capture.recording.countdown",
        "capture.recording.active",
        "capture.recording.elapsed",
        "capture.status.cancelled",
        "capture.status.finished",
        "editor.placeholder.title",
        "editor.placeholder.summary",
        "error.recording.disk_failed",
        "error.recording.empty",
    }
    assert required_keys.issubset(pt_br.keys())
    for key in required_keys:
        assert pt_br[key].strip()
        assert en[key].strip()
        assert _placeholders(pt_br[key]) == _placeholders(en[key])
