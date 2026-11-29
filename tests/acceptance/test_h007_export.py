"""Testes de aceitacao da historia H-007 (RF-07, RNF-02, RNF-04, RNF-05 e RNF-06)."""

from __future__ import annotations

import errno
import gc
import hashlib
import json
import shutil
import socket
import string
import struct
import subprocess
import threading
import time
import tkinter as tk
from collections.abc import Callable, Iterator, Sequence
from pathlib import Path
from typing import cast

import pytest
from PIL import Image

from litegif.app import create_app_context
from litegif.core.annotations import Annotation
from litegif.core.capture import CaptureTargetService, RecordingController
from litegif.core.errors import LiteGifError
from litegif.core.export_service import ExportService
from litegif.core.gif_encoder import EncodeResult, GifEncoder
from litegif.core.i18n import SUPPORTED_LANGUAGES, locales_directory
from litegif.core.models import RecordingSession, Region
from litegif.core.profiles import ExportOptions
from litegif.core.session import SESSION_DIR_PREFIX, SessionManager
from litegif.core.timeline import TimelineState
from litegif.platform.contracts import MonitorInfo, PermissionStatus, WindowInfo
from litegif.platform.macos_os import MacOSClipboardAdapter
from litegif.platform.windows_os import (
    CF_HDROP,
    DROPFILES_HEADER_SIZE,
    WindowsClipboardAdapter,
    build_dropfiles_payload,
)
from litegif.ui.editor_view import EditorView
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


class _StubClipboard:
    def __init__(self, *, fail_reason: str | None = None) -> None:
        self.copied_paths: list[Path] = []
        self.fail_reason = fail_reason

    def copy_file(self, file_path: Path) -> None:
        if self.fail_reason is not None:
            raise LiteGifError("error.clipboard.failed", reason=self.fail_reason)
        assert file_path.is_file()
        self.copied_paths.append(file_path)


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
    width: int = 200,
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


def _build_window(
    tk_root: tk.Tk,
    config_dir: Path,
    temp_dir: Path,
    *,
    clipboard: _StubClipboard | None = None,
    confirm_discard=None,
    system_locale: str = "pt_BR",
    encoder: GifEncoder | None = None,
) -> tuple[tk.Tk, MainWindow, SessionManager, _StubClipboard]:
    cap = _StubCapturer()
    clip = clipboard or _StubClipboard()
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
    export_service = ExportService(
        encoder=encoder or GifEncoder(),
        settings_store=ctx.settings_store,
        settings=ctx.settings,
        clipboard_adapter=clip,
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
        export_service=export_service,
    )
    return host, window, ctx.session_manager, clip


def _wait_for_export(host: tk.Tk, ev: EditorView, *, timeout_s: float = 15.0) -> None:
    deadline = time.monotonic() + timeout_s
    while time.monotonic() < deadline:
        ev.drain_encode_events()
        host.update_idletasks()
        if not ev.is_generating_gif and ev._encode_thread is None:
            ev.drain_encode_events()
            return
        time.sleep(0.02)
    raise AssertionError("Tempo esgotado aguardando termino da exportacao de GIF")


def _assert_valid_gif(path: Path) -> tuple[tuple[int, int], int]:
    assert path.exists()
    raw = path.read_bytes()
    assert raw[:6] in (b"GIF87a", b"GIF89a")
    with Image.open(path) as img:
        assert img.format == "GIF"
        return img.size, getattr(img, "n_frames", 1)


def _hash_pngs(session: RecordingSession) -> dict[str, str]:
    return {
        p.name: hashlib.sha256(p.read_bytes()).hexdigest()
        for p in sorted(session.frames_dir.glob("*.png"))
    }


def test_ct_h007_01_save_gif_with_edits_confirmation_and_cache(
    isolated_config_dir: Path,
    tmp_path: Path,
    tk_root: tk.Tk,
) -> None:
    """CT-H-007-01 (CA-1): Salvar GIF aplica cortes, anotacao e perfil, confirma e usa cache."""
    temp_dir = tmp_path / "sessions"
    temp_dir.mkdir()
    out_dir = tmp_path / "exports"
    out_dir.mkdir()

    encode_calls = 0
    real_enc = GifEncoder()

    class _CountingEncoder(GifEncoder):
        def encode(
            self,
            session: RecordingSession,
            output_path: Path,
            options: ExportOptions | None = None,
            *,
            timeline: TimelineState | None = None,
            annotations: Sequence[Annotation] = (),
            cancel_event: threading.Event | None = None,
            on_progress: Callable[[float], None] | None = None,
        ) -> EncodeResult:
            nonlocal encode_calls
            encode_calls += 1
            return real_enc.encode(
                session,
                output_path,
                options,
                timeline=timeline,
                annotations=annotations,
                cancel_event=cancel_event,
                on_progress=on_progress,
            )

    host, window, sm, _clip = _build_window(
        tk_root, isolated_config_dir, temp_dir, encoder=_CountingEncoder()
    )
    colors = [
        (200, 20, 20),  # q1 cortado
        (20, 180, 20),  # q2 mantido
        (20, 20, 200),  # q3 removido no meio
        (20, 20, 20),   # q4 mantido com anotacao
        (180, 180, 20),  # q5 cortado
    ]
    try:
        session = _create_colored_session(sm, colors, width=200, height=120, step_ms=200)
        window.open_editor_for_session(session)
        host.update_idletasks()
        ev = window.editor_view

        # Trim [200, 800), remove q3 [400, 600), retangulo amarelo em q4 e perfil Leve.
        assert ev.apply_trim(200, 800) is True
        ev.set_cut_selection(400, 600)
        assert ev.remove_selected_segment() is True
        ann = ev.add_rect_annotation()
        assert ann is not None
        ev._ann_color_var.set("Amarelo")
        ev._ann_full_gif_var.set(False)
        ev._on_full_gif_toggled()
        ev._ann_start_var.set("0.6")
        ev._ann_end_var.set("0.8")
        assert ev.apply_annotation_properties() is True
        ev.quality_panel.select_profile("light")

        dest_file = out_dir / "fluxo_final.gif"
        ev._ask_save_path = lambda _init, _name: str(dest_file)
        assert ev.save_gif() is True
        _wait_for_export(host, ev)

        size, n_frames = _assert_valid_gif(dest_file)
        assert size == (120, 72)  # 200x120 * 0.60 (perfil Leve)
        assert n_frames == 2
        assert encode_calls == 1
        assert "fluxo_final.gif" in ev.quality_panel._status_lbl.cget("text")
        assert "GIF salvo em" in ev.quality_panel._status_lbl.cget("text")
        assert "fluxo_final.gif" in window._status_lbl.cget("text")

        # Segundo salvamento com a mesma assinatura reutiliza export_cache.gif (sem re-encodar).
        dest_file_2 = out_dir / "fluxo_copia.gif"
        ev._ask_save_path = lambda _init, _name: str(dest_file_2)
        assert ev.save_gif() is True
        _wait_for_export(host, ev)
        _assert_valid_gif(dest_file_2)
        assert encode_calls == 1
    finally:
        window.close()
    assert _leftover_session_dirs(temp_dir) == []


def test_ct_h007_02_remembers_last_save_dir_and_profile(
    isolated_config_dir: Path,
    tmp_path: Path,
    tk_root: tk.Tk,
) -> None:
    """CT-H-007-02 (CA-2): dialogo lembra last_save_dir e last_profile entre reinicios."""
    temp_dir = tmp_path / "sessions"
    temp_dir.mkdir()
    folder_a = tmp_path / "pasta_a"
    folder_a.mkdir()

    seen_initial_dirs: list[str | None] = []

    host1, window1, sm1, _ = _build_window(tk_root, isolated_config_dir, temp_dir)
    try:
        s1 = _create_colored_session(sm1, [(10, 80, 160), (20, 120, 200)])
        window1.open_editor_for_session(s1)
        ev1 = window1.editor_view
        ev1.quality_panel.select_profile("high")

        def _pick_first(init_dir: str | None, _name: str) -> str:
            seen_initial_dirs.append(init_dir)
            return str(folder_a / "primeiro.gif")

        ev1._ask_save_path = _pick_first
        assert ev1.save_gif() is True
        _wait_for_export(host1, ev1)
        assert seen_initial_dirs == [None]
        assert (folder_a / "primeiro.gif").is_file()

        # Segunda abertura na mesma sessao ja traz pasta_a pre-selecionada.
        def _pick_second(init_dir: str | None, _name: str) -> str:
            seen_initial_dirs.append(init_dir)
            return ""  # cancela dialogo

        ev1._ask_save_path = _pick_second
        assert ev1.save_gif() is False
        assert seen_initial_dirs[-1] == str(folder_a)
    finally:
        window1.close()

    # Reinicia app (nova janela lendo config.json persistido).
    host2, window2, sm2, _ = _build_window(tk_root, isolated_config_dir, temp_dir)
    try:
        assert window2.settings.last_save_dir == str(folder_a)
        assert window2.settings.last_profile == "high"
        s2 = _create_colored_session(sm2, [(30, 30, 30)])
        window2.open_editor_for_session(s2)
        ev2 = window2.editor_view
        ev2._ask_save_path = lambda init_dir, _n: (seen_initial_dirs.append(init_dir) or "")
        assert ev2.save_gif() is False
        assert seen_initial_dirs[-1] == str(folder_a)

        # Se a pasta salva for apagada do disco, faz fallback seguro para None.
        shutil.rmtree(folder_a)
        assert ev2.export_service.initial_save_dir() is None
    finally:
        window2.close()
    assert _leftover_session_dirs(temp_dir) == []


def test_ct_h007_03_copy_gif_ui_and_platform_adapters(
    isolated_config_dir: Path,
    tmp_path: Path,
    tk_root: tk.Tk,
) -> None:
    """CT-H-007-03 (CA-3): Copiar GIF na UI + contratos Windows CF_HDROP e macOS osascript."""
    temp_dir = tmp_path / "sessions"
    temp_dir.mkdir()
    host, window, sm, clip = _build_window(tk_root, isolated_config_dir, temp_dir)
    try:
        session = _create_colored_session(sm, [(100, 50, 200), (200, 100, 50)])
        window.open_editor_for_session(session)
        ev = window.editor_view

        assert ev.copy_gif() is True
        _wait_for_export(host, ev)
        assert len(clip.copied_paths) == 1
        _assert_valid_gif(clip.copied_paths[0])
        assert "GIF copiado" in ev.quality_panel._status_lbl.cget("text")
        assert "GIF copiado" in window._status_lbl.cget("text")

        # Erro no clipboard exibe mensagem localizada sem fechar o app.
        clip.fail_reason = "clipboard locked"
        assert ev.copy_gif() is True
        _wait_for_export(host, ev)
        assert window._error_key == "error.clipboard.failed"
        assert "clipboard locked" in window._error_lbl.cget("text")
    finally:
        window.close()

    # Validacao dos contratos dos adaptadores nativos Windows (CF_HDROP) e macOS (osascript).
    sample = tmp_path / "sample clip.gif"
    sample.write_bytes(b"GIF89a")

    payload = build_dropfiles_payload(sample)
    offset, px, py, fnc, fwide = struct.unpack("<IiiII", payload[:DROPFILES_HEADER_SIZE])
    assert (offset, px, py, fnc, fwide) == (20, 0, 0, 0, 1)
    assert payload[DROPFILES_HEADER_SIZE:] == (
        str(sample.resolve()).encode("utf-16le") + b"\x00\x00\x00\x00"
    )

    # WindowsClipboardAdapter sucesso (posse transferida -> nao chama GlobalFree) e falha (libera).
    calls: list[tuple[str, object]] = []

    class _FakeKernel32:
        def GlobalAlloc(self, flags: int, size: int) -> int:
            calls.append(("GlobalAlloc", size))
            return 1001

        def GlobalLock(self, h: int) -> int:
            return 2002

        def GlobalUnlock(self, h: int) -> int:
            return 1

        def GlobalFree(self, h: int) -> int:
            calls.append(("GlobalFree", h))
            return 0

    class _FakeUser32:
        def __init__(self, *, fail_set: bool = False) -> None:
            self.fail_set = fail_set

        def OpenClipboard(self, _hwnd: object) -> int:
            return 1

        def EmptyClipboard(self) -> int:
            return 1

        def SetClipboardData(self, fmt: int, handle: int) -> int:
            calls.append(("SetClipboardData", (fmt, handle)))
            return 0 if self.fail_set else handle

        def CloseClipboard(self) -> int:
            calls.append(("CloseClipboard", True))
            return 1

    win_ok = WindowsClipboardAdapter(
        user32=_FakeUser32(fail_set=False),
        kernel32=_FakeKernel32(),
        memmove_fn=lambda _dst, _src, _n: None,
    )
    win_ok.copy_file(sample)
    assert ("SetClipboardData", (CF_HDROP, 1001)) in calls
    assert not any(c[0] == "GlobalFree" for c in calls)

    calls.clear()
    win_fail = WindowsClipboardAdapter(
        user32=_FakeUser32(fail_set=True),
        kernel32=_FakeKernel32(),
        memmove_fn=lambda _dst, _src, _n: None,
    )
    with pytest.raises(LiteGifError) as exc_win:
        win_fail.copy_file(sample)
    assert exc_win.value.code == "error.clipboard.failed"
    assert ("GlobalFree", 1001) in calls
    assert ("CloseClipboard", True) in calls

    # MacOSClipboardAdapter usa osascript com shell=False e caminho via argv.
    mac_cmds: list[tuple[list[str], bool]] = []

    def _fake_run(cmd: list[str], **kwargs: object) -> subprocess.CompletedProcess[str]:
        mac_cmds.append((list(cmd), bool(kwargs.get("shell", False))))
        return subprocess.CompletedProcess(cmd, 0, "", "")

    MacOSClipboardAdapter(runner=_fake_run).copy_file(sample)
    assert len(mac_cmds) == 1
    assert mac_cmds[0][1] is False
    assert mac_cmds[0][0][0] == "osascript"
    assert mac_cmds[0][0][-1] == str(sample.resolve())
    assert _leftover_session_dirs(temp_dir) == []


def test_ct_h007_04_permission_and_disk_full_errors_recover(
    isolated_config_dir: Path,
    tmp_path: Path,
    tk_root: tk.Tk,
    monkeypatch: pytest.MonkeyPatch,
) -> None:
    """CT-H-007-04 (CA-4 / RNF-05): PermissionError e ENOSPC exibem erro sem .tmp e recuperam."""
    temp_dir = tmp_path / "sessions"
    temp_dir.mkdir()
    blocked_dir = tmp_path / "blocked"
    blocked_dir.mkdir()
    ok_dir = tmp_path / "ok_dir"
    ok_dir.mkdir()

    host, window, sm, _ = _build_window(tk_root, isolated_config_dir, temp_dir)
    real_copyfile = shutil.copyfile
    try:
        session = _create_colored_session(sm, [(40, 120, 200), (200, 120, 40)])
        window.open_editor_for_session(session)
        ev = window.editor_view

        # 1) Simula PermissionError ao copiar para destino bloqueado.
        def _fail_perm(src: object, dst: object, *a: object, **kw: object) -> object:
            if Path(str(dst)).parent == blocked_dir:
                raise PermissionError("Access denied")
            return real_copyfile(src, dst, *a, **kw)  # type: ignore[arg-type]

        monkeypatch.setattr(shutil, "copyfile", _fail_perm)
        ev._ask_save_path = lambda _i, _n: str(blocked_dir / "sem_perm.gif")
        assert ev.save_gif() is True
        _wait_for_export(host, ev)
        assert window._error_key == "error.save.failed"
        assert "Access denied" in window._error_lbl.cget("text")
        assert list(blocked_dir.iterdir()) == []

        # 2) Simula disco cheio (ENOSPC).
        def _fail_enospc(src: object, dst: object, *a: object, **kw: object) -> object:
            if Path(str(dst)).parent == blocked_dir:
                raise OSError(errno.ENOSPC, "No space left on device")
            return real_copyfile(src, dst, *a, **kw)  # type: ignore[arg-type]

        monkeypatch.setattr(shutil, "copyfile", _fail_enospc)
        ev._ask_save_path = lambda _i, _n: str(blocked_dir / "cheio.gif")
        assert ev.save_gif() is True
        _wait_for_export(host, ev)
        assert window._error_key == "error.save.failed"
        assert "No space left on device" in window._error_lbl.cget("text")
        assert list(blocked_dir.iterdir()) == []

        # 3) Escolhe outro local valido e salva com sucesso (limpando erro).
        ok_dest = ok_dir / "recuperado.gif"
        ev._ask_save_path = lambda _i, _n: str(ok_dest)
        assert ev.save_gif() is True
        _wait_for_export(host, ev)
        assert window._error_key is None
        _assert_valid_gif(ok_dest)
    finally:
        window.close()
    assert _leftover_session_dirs(temp_dir) == []


def test_ct_h007_05_cancel_save_dialog_silently(
    isolated_config_dir: Path,
    tmp_path: Path,
    tk_root: tk.Tk,
) -> None:
    """CT-H-007-05 (Borda): cancelar dialogo de salvar nao escreve arquivo nem mostra erro."""
    temp_dir = tmp_path / "sessions"
    temp_dir.mkdir()
    _, window, sm, _ = _build_window(tk_root, isolated_config_dir, temp_dir)
    try:
        session = _create_colored_session(sm, [(20, 40, 60)])
        window.open_editor_for_session(session)
        ev = window.editor_view
        ev._ask_save_path = lambda _i, _n: ""

        assert ev.save_gif() is False
        assert ev.is_generating_gif is False
        assert window._error_key is None
        assert window.settings.last_save_dir == ""
    finally:
        window.close()
    assert _leftover_session_dirs(temp_dir) == []


def test_ct_h007_06_cancel_double_click_and_close_during_export(
    isolated_config_dir: Path,
    tmp_path: Path,
    tk_root: tk.Tk,
) -> None:
    """CT-H-007-06 (Concorrencia/RNF-04): cancelar Salvar/Copiar, duplo clique e fechar app."""
    temp_dir = tmp_path / "sessions"
    temp_dir.mkdir()
    worker_started = threading.Event()
    real_enc = GifEncoder()

    class _PausingEncoder(GifEncoder):
        def encode(
            self,
            session: RecordingSession,
            output_path: Path,
            options: ExportOptions | None = None,
            *,
            timeline: TimelineState | None = None,
            annotations: Sequence[Annotation] = (),
            cancel_event: threading.Event | None = None,
            on_progress: Callable[[float], None] | None = None,
        ) -> EncodeResult:
            worker_started.set()
            if cancel_event is not None:
                cancel_event.wait(timeout=3.0)
            return real_enc.encode(
                session,
                output_path,
                options,
                timeline=timeline,
                annotations=annotations,
                cancel_event=cancel_event,
                on_progress=on_progress,
            )

    host, window, sm, clip = _build_window(
        tk_root, isolated_config_dir, temp_dir, encoder=_PausingEncoder()
    )
    try:
        session = _create_colored_session(sm, [(10, 10, 10), (90, 90, 90)])
        window.open_editor_for_session(session)
        ev = window.editor_view

        # Cancelar geracao disparada por Salvar GIF + duplo clique ignorado.
        dest = tmp_path / "cancelado.gif"
        ev._ask_save_path = lambda _i, _n: str(dest)
        assert ev.save_gif() is True
        assert worker_started.wait(timeout=3.0)
        assert ev.save_gif() is False  # duplo clique bloqueado
        assert ev.copy_gif() is False

        ev.cancel_gif_generation(wait=True)
        host.update_idletasks()
        assert not dest.exists()
        assert not list(tmp_path.glob("*.tmp"))
        assert ev.quality_panel._status_lbl.cget("text") == "Geração cancelada"

        # Fechar app durante Copiar GIF em andamento nao falha e limpa temporarios.
        worker_started.clear()
        assert ev.copy_gif() is True
        assert worker_started.wait(timeout=3.0)
        window.close()
        assert clip.copied_paths == []
    finally:
        if host.winfo_exists():
            window.close()
    assert _leftover_session_dirs(temp_dir) == []


def test_ct_h007_07_rnf02_export_fully_offline(
    tmp_path: Path,
    monkeypatch: pytest.MonkeyPatch,
) -> None:
    """CT-H-007-07 (RNF-02): gerar, salvar e copiar GIF operam 100% offline sem sockets."""
    def _deny_socket(*_a: object, **_kw: object) -> None:
        raise OSError("network disabled for RNF-02 test")

    monkeypatch.setattr(socket, "socket", _deny_socket)
    sm = SessionManager(base_temp_dir=tmp_path / "sessions")
    clip = _StubClipboard()
    try:
        session = _create_colored_session(sm, [(50, 100, 150), (150, 100, 50)])
        svc = ExportService(clipboard_adapter=clip)
        dest = tmp_path / "offline.gif"
        res_save = svc.save_gif(session, dest, ExportOptions(profile_id="light"))
        res_copy = svc.copy_gif(session, ExportOptions(profile_id="light"))
        assert not res_save.cancelled and not res_copy.cancelled
        _assert_valid_gif(dest)
        assert len(clip.copied_paths) == 1
    finally:
        sm.cleanup_all_active()


def test_ct_h007_08_non_destructive_and_temp_cleanup(
    isolated_config_dir: Path,
    tmp_path: Path,
    tk_root: tk.Tk,
) -> None:
    """CT-H-007-08 (RNF-04): PNGs intactos, GIF salvo preservado e temporarios limpos ao fechar."""
    temp_dir = tmp_path / "sessions"
    temp_dir.mkdir()
    saved_path = tmp_path / "meu_gif.gif"
    host, window, sm, _ = _build_window(tk_root, isolated_config_dir, temp_dir)
    try:
        session = _create_colored_session(sm, [(15, 30, 45), (60, 75, 90)])
        before_hashes = _hash_pngs(session)

        window.open_editor_for_session(session)
        ev = window.editor_view
        ev._ask_save_path = lambda _i, _n: str(saved_path)
        assert ev.save_gif() is True
        _wait_for_export(host, ev)
        assert ev.copy_gif() is True
        _wait_for_export(host, ev)

        assert _hash_pngs(session) == before_hashes
        assert (session.session_dir / "export_cache.gif").is_file()
        assert (session.session_dir / "clipboard.gif").is_file()
    finally:
        window.close()

    assert _leftover_session_dirs(temp_dir) == []
    _assert_valid_gif(saved_path)


def test_ct_h007_09_live_language_switch_export_and_errors(
    isolated_config_dir: Path,
    tmp_path: Path,
    tk_root: tk.Tk,
) -> None:
    """CT-H-007-09 (RF-07/RF-08/RNF-06): troca PT-BR/EN atualiza botoes, feedback e erros."""
    temp_dir = tmp_path / "sessions"
    temp_dir.mkdir()
    host, window, sm, clip = _build_window(
        tk_root, isolated_config_dir, temp_dir, system_locale="pt_BR"
    )
    try:
        session = _create_colored_session(sm, [(10, 20, 30), (40, 50, 60)])
        window.open_editor_for_session(session)
        ev = window.editor_view
        qp = ev.quality_panel

        # Salva e confirma feedback em PT-BR.
        dest = tmp_path / "demo.gif"
        ev._ask_save_path = lambda _i, _n: str(dest)
        assert ev.save_gif() is True
        _wait_for_export(host, ev)
        assert qp._save_btn.cget("text") == "Salvar GIF"
        assert qp._copy_btn.cget("text") == "Copiar GIF"
        assert "GIF salvo em demo.gif" in qp._status_lbl.cget("text")

        # Troca ao vivo para English.
        window.select_language("English")
        host.update()
        assert qp._save_btn.cget("text") == "Save GIF"
        assert qp._copy_btn.cget("text") == "Copy GIF"
        assert "GIF saved to demo.gif" in qp._status_lbl.cget("text")

        # Copia e depois dispara erro de clipboard para validar retraducao do erro.
        assert ev.copy_gif() is True
        _wait_for_export(host, ev)
        assert "GIF copied to clipboard" in qp._status_lbl.cget("text")

        clip.fail_reason = "busy"
        assert ev.copy_gif() is True
        _wait_for_export(host, ev)
        assert "Could not copy the GIF" in window._error_lbl.cget("text")

        window.select_language("Português (Brasil)")
        host.update()
        assert "Não foi possível copiar o GIF" in window._error_lbl.cget("text")
    finally:
        window.close()
    assert _leftover_session_dirs(temp_dir) == []


def test_ct_h007_10_rnf06_export_i18n_parity() -> None:
    """CT-H-007-10 (RNF-06): paridade 100% pt-BR/en nas chaves de salvar, copiar e erros."""
    loc_dir = locales_directory()
    catalogs = {
        lang: json.loads((loc_dir / f"{lang}.json").read_text(encoding="utf-8"))
        for lang in SUPPORTED_LANGUAGES
    }
    pt_br = catalogs["pt-BR"]
    en = catalogs["en"]

    assert set(pt_br.keys()) == set(en.keys())
    required_keys = {
        "editor.action.save_gif",
        "editor.action.copy_gif",
        "editor.export.save_dialog_title",
        "editor.export.saved",
        "editor.export.copied",
        "error.save.failed",
        "error.clipboard.failed",
    }
    assert required_keys.issubset(pt_br.keys())
    for key in required_keys:
        assert pt_br[key].strip()
        assert en[key].strip()
        assert _placeholders(pt_br[key]) == _placeholders(en[key])


def test_ct_b014_01_save_gif_preserves_dotted_filenames_via_editor_view(
    isolated_config_dir: Path,
    tmp_path: Path,
    tk_root: tk.Tk,
) -> None:
    """CT-B-014-01 (B-014): Salvar GIF via EditorView preserva pontos no nome com .gif."""
    temp_dir = tmp_path / "sessions"
    temp_dir.mkdir()
    out_dir = tmp_path / "pasta.v2"
    out_dir.mkdir()
    host, window, sm, _clip = _build_window(
        tk_root, isolated_config_dir, temp_dir, system_locale="pt_BR"
    )
    try:
        session = _create_colored_session(
            sm,
            [(220, 40, 40), (40, 200, 40), (40, 40, 220)],
            width=180,
            height=110,
            step_ms=120,
        )
        window.open_editor_for_session(session)
        host.update_idletasks()
        ev = window.editor_view
        qp = ev.quality_panel

        cases = [
            ("demo.v1", "demo.v1.gif"),
            ("relatorio.2026.final", "relatorio.2026.final.gif"),
            ("clip.GIF", "clip.GIF"),
        ]
        for raw_name, expected_name in cases:
            chosen = out_dir / raw_name
            ev._ask_save_path = lambda _init, _name, p=chosen: str(p)
            assert ev.save_gif() is True
            _wait_for_export(host, ev)

            expected_path = out_dir / expected_name
            assert expected_path.is_file()
            assert f"GIF salvo em {expected_name}" in qp._status_lbl.cget("text")
            with Image.open(expected_path) as gif:
                assert gif.format == "GIF"
            assert list(out_dir.glob("*.tmp*")) == []

        assert sorted(p.name for p in out_dir.iterdir()) == sorted(
            expected for _, expected in cases
        )
        assert not (out_dir / "demo.gif").exists()
        assert not (out_dir / "relatorio.2026.gif").exists()
        assert not (out_dir / "clip.GIF.gif").exists()

        # Troca ao vivo para English mantem o nome exato do ultimo arquivo salvo.
        window.select_language("English")
        host.update()
        assert "GIF saved to clip.GIF" in qp._status_lbl.cget("text")
    finally:
        window.close()
    assert _leftover_session_dirs(temp_dir) == []
