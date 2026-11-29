"""Testes unitarios de ExportService: cache, escrita atomica, last_save_dir e erro IO."""

from __future__ import annotations

from pathlib import Path

import pytest
from PIL import Image

from litegif.core.annotations import AnnotationKind, AnnotationStore
from litegif.core.errors import LiteGifError
from litegif.core.export_service import ExportService
from litegif.core.gif_encoder import EncodeResult, GifEncoder
from litegif.core.models import RecordingSession
from litegif.core.profiles import ExportOptions
from litegif.core.session import SessionManager
from litegif.core.settings import AppSettings, SettingsStore
from litegif.core.timeline import TimelineState


class _CountingEncoder(GifEncoder):
    def __init__(self) -> None:
        super().__init__()
        self.encode_calls = 0

    def encode(self, *args: object, **kwargs: object) -> EncodeResult:
        self.encode_calls += 1
        return super().encode(*args, **kwargs)  # type: ignore[arg-type]


class _FakeClipboard:
    def __init__(self, *, should_fail: bool = False) -> None:
        self.copied_paths: list[Path] = []
        self.should_fail = should_fail

    def copy_file(self, file_path: Path) -> None:
        if self.should_fail:
            raise LiteGifError("error.clipboard.failed", reason="clipboard busy")
        self.copied_paths.append(file_path)


def _create_session(tmp_path: Path, count: int = 4) -> tuple[SessionManager, RecordingSession]:
    manager = SessionManager(base_temp_dir=tmp_path)
    session = manager.create_session(width=120, height=80)
    for idx in range(count):
        img = Image.new("RGB", (120, 80), color=(idx * 50, 90, 150))
        try:
            manager.add_frame(session, img, timestamp_ms=idx * 100, duration_ms=100)
        finally:
            img.close()
    manager.save_manifest(session)
    return manager, session


def test_save_gif_caches_export_persists_last_save_dir_and_copy_reuses_cache(
    tmp_path: Path,
    isolated_config_dir: Path,
) -> None:
    manager, session = _create_session(tmp_path)
    store = SettingsStore(isolated_config_dir)
    settings = store.load()
    encoder = _CountingEncoder()
    clipboard = _FakeClipboard()
    svc = ExportService(
        encoder=encoder,
        settings_store=store,
        settings=settings,
        clipboard_adapter=clipboard,
    )

    try:
        assert svc.initial_save_dir() is None
        tl = TimelineState(session)
        tl.set_trim(0, 300)
        anns = AnnotationStore()
        anns.add(AnnotationKind.RECT, x=10, y=10, x2=60, y2=50, color="#ef4444")

        dest_dir = tmp_path / "meus_gifs"
        dest_file = dest_dir / "demo"  # sem extensao -> deve virar demo.gif
        options = ExportOptions("light")

        saved = svc.save_gif(
            session,
            dest_file,
            options,
            timeline=tl,
            annotations=anns.items,
        )
        assert not saved.cancelled
        assert saved.output_path == dest_dir / "demo.gif"
        assert saved.output_path.is_file()
        assert saved.size_bytes > 0
        assert encoder.encode_calls == 1

        # Persistencia de last_save_dir e last_profile
        reloaded = store.load()
        assert reloaded.last_save_dir == str(dest_dir)
        assert reloaded.last_profile == "light"
        assert svc.initial_save_dir() == dest_dir

        # Copiar GIF com mesmo estado reutiliza cache sem recodificar
        copied = svc.copy_gif(
            session,
            options,
            timeline=tl,
            annotations=anns.items,
        )
        assert not copied.cancelled
        assert encoder.encode_calls == 1
        assert len(clipboard.copied_paths) == 1
        assert clipboard.copied_paths[0].is_file()
        assert clipboard.copied_paths[0].parent == session.session_dir

        # Alterar perfil invalida cache e recodifica
        copied_high = svc.copy_gif(
            session,
            ExportOptions("high"),
            timeline=tl,
            annotations=anns.items,
        )
        assert not copied_high.cancelled
        assert encoder.encode_calls == 2
    finally:
        manager.cleanup_all_active()


def test_save_gif_handles_permission_and_disk_full_errors_without_leaving_tmp(
    tmp_path: Path,
    isolated_config_dir: Path,
    monkeypatch: pytest.MonkeyPatch,
) -> None:
    import shutil

    manager, session = _create_session(tmp_path)
    store = SettingsStore(isolated_config_dir)
    settings = AppSettings()
    svc = ExportService(
        settings_store=store,
        settings=settings,
        clipboard_adapter=_FakeClipboard(),
    )

    try:
        out_dir = tmp_path / "readonly"
        out_dir.mkdir()
        dest = out_dir / "blocked.gif"

        def _deny(_src: object, _dst: object) -> None:
            raise PermissionError("Access denied")

        monkeypatch.setattr(shutil, "copyfile", _deny)

        with pytest.raises(LiteGifError) as exc_info:
            svc.save_gif(session, dest, ExportOptions("balanced"))
        assert exc_info.value.code == "error.save.failed"
        assert "Access denied" in str(exc_info.value.params["reason"])
        assert not dest.exists()
        assert list(out_dir.glob("*.tmp")) == []
        assert settings.last_save_dir == ""
    finally:
        manager.cleanup_all_active()


def test_editor_view_save_remembers_last_dir_copy_error_recovery_and_retranslate(
    tk_root: object,
    isolated_config_dir: Path,
    tmp_path: Path,
    monkeypatch: pytest.MonkeyPatch,
) -> None:
    import shutil
    import time
    import tkinter as tk
    from typing import cast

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

    temp_dir = tmp_path / "sessions"
    temp_dir.mkdir()
    ctx = create_app_context(isolated_config_dir, system_locale="pt_BR", temp_dir=temp_dir)
    clipboard = _FakeClipboard()
    export_svc = ExportService(
        settings_store=ctx.settings_store,
        settings=ctx.settings,
        clipboard_adapter=clipboard,
    )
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
        export_service=export_svc,
    )

    def _wait_job() -> None:
        deadline = time.monotonic() + 5.0
        while window.editor_view.is_generating_gif and time.monotonic() < deadline:
            time.sleep(0.01)
        window.editor_view._encode_poll_tick()
        host.update()

    try:
        session = window.session_manager.create_session(width=120, height=80)
        for idx in range(4):
            img = Image.new("RGB", (120, 80), color=(idx * 50, 70, 130))
            try:
                window.session_manager.add_frame(
                    session, img, timestamp_ms=idx * 100, duration_ms=100
                )
            finally:
                img.close()
        window.session_manager.save_manifest(session)

        window.open_editor_for_session(session)
        host.update()
        ev = window.editor_view
        qp = ev.quality_panel

        # 1. Cancelar dialogo de salvar nao gera erro nem arquivo
        ev._ask_save_path = lambda _dir, _name: ""
        assert ev.save_gif() is False
        assert window._error_lbl.cget("text") == ""

        # 2. Salvar GIF em pasta escolhida exibe confirmacao com tamanho final
        seen_initial_dirs: list[str | None] = []
        out_dir = tmp_path / "exports"
        out_dir.mkdir()
        first_dest = out_dir / "exemplo.gif"

        def _pick_first(init_dir: str | None, _name: str) -> str:
            seen_initial_dirs.append(init_dir)
            return str(first_dest)

        ev._ask_save_path = _pick_first
        assert ev.save_gif() is True
        _wait_job()

        assert seen_initial_dirs == [None]
        assert first_dest.is_file()
        assert "exemplo.gif" in qp._status_lbl.cget("text")
        assert "exemplo.gif" in window._status_lbl.cget("text")

        # 3. Abrir dialogo novamente pre-seleciona ultima pasta usada (CA-2)
        second_dest = out_dir / "exemplo2.gif"

        def _pick_second(init_dir: str | None, _name: str) -> str:
            seen_initial_dirs.append(init_dir)
            return str(second_dest)

        ev._ask_save_path = _pick_second
        assert ev.save_gif() is True
        _wait_job()
        assert seen_initial_dirs == [None, str(out_dir)]
        assert second_dest.is_file()

        # 4. Copiar GIF coloca arquivo no clipboard e mostra confirmacao visual (CA-3)
        assert ev.copy_gif() is True
        _wait_job()
        assert len(clipboard.copied_paths) == 1
        assert "área de transferência" in qp._status_lbl.cget("text")

        # Retranslate PT-BR -> EN atualiza botoes e confirmacao imediatamente
        window.select_language("English")
        host.update()
        assert qp._save_btn.cget("text") == "Save GIF"
        assert qp._copy_btn.cget("text") == "Copy GIF"
        assert "copied to clipboard" in qp._status_lbl.cget("text")

        # 5. Erro de escrita/disco cheio nao fecha o app e permite escolher outro local (CA-4)
        real_copy = shutil.copyfile

        def _fail_write(_src: object, _dst: object) -> None:
            raise OSError("No space left on device")

        monkeypatch.setattr(shutil, "copyfile", _fail_write)
        assert ev.save_gif_to_path(out_dir / "falha.gif") is True
        _wait_job()
        assert "No space left on device" in window._error_lbl.cget("text")
        assert not qp._save_btn.instate(["disabled"])

        # Escolher outro local apos o erro funciona normalmente
        monkeypatch.setattr(shutil, "copyfile", real_copy)
        fallback_dest = tmp_path / "outro_local.gif"
        assert ev.save_gif_to_path(fallback_dest) is True
        _wait_job()
        assert fallback_dest.is_file()
        assert window._error_lbl.cget("text") == ""

        # Fechar limpa temporarios (incluindo export_cache.gif e clipboard.gif)
        window.close()
        assert list(temp_dir.glob(f"{SESSION_DIR_PREFIX}*")) == []
    finally:
        if host.winfo_exists():
            window.close()


@pytest.mark.parametrize(
    ("input_name", "expected_name"),
    [
        ("demo.v1", "demo.v1.gif"),
        ("relatorio.2026.final", "relatorio.2026.final.gif"),
        ("demo", "demo.gif"),
        ("demo.gif", "demo.gif"),
        ("DEMO.GIF", "DEMO.GIF"),
        ("demo.v1.Gif", "demo.v1.Gif"),
    ],
)
def test_save_gif_appends_gif_preserving_dotted_filenames_without_duplicating(
    tmp_path: Path,
    isolated_config_dir: Path,
    input_name: str,
    expected_name: str,
) -> None:
    """Regressao B-014: nomes com ponto sem .gif preservam o nome completo ao acrescentar .gif."""
    manager, session = _create_session(tmp_path)
    store = SettingsStore(isolated_config_dir)
    settings = store.load()
    svc = ExportService(
        settings_store=store,
        settings=settings,
        clipboard_adapter=_FakeClipboard(),
    )
    try:
        out_dir = tmp_path / "exports"
        saved = svc.save_gif(session, out_dir / input_name, ExportOptions("light"))
        expected_path = out_dir / expected_name

        assert not saved.cancelled
        assert saved.output_path == expected_path
        assert expected_path.is_file()
        assert [p.name for p in out_dir.iterdir()] == [expected_name]
        with Image.open(expected_path) as gif:
            assert gif.format == "GIF"
    finally:
        manager.cleanup_all_active()
