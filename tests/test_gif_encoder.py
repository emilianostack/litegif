"""Testes unitarios de GifEncoder, RNF-03 (<= 50% Alta) e cancelamento (H-006 T2/T3)."""

from __future__ import annotations

import threading
from pathlib import Path

from PIL import Image, ImageDraw

from litegif.core.annotations import AnnotationKind, AnnotationStore
from litegif.core.gif_encoder import GifEncoder
from litegif.core.models import RecordingSession
from litegif.core.profiles import ExportOptions
from litegif.core.session import SessionManager
from litegif.core.timeline import TimelineState


def _build_reference_recording(
    tmp_path: Path,
    frame_count: int = 20,
) -> tuple[SessionManager, RecordingSession]:
    """Cria gravacao de referencia simulando tela rica com gradiente, painel e movimento."""
    manager = SessionManager(base_temp_dir=tmp_path)
    width, height = 480, 270
    session = manager.create_session(width=width, height=height)

    for idx in range(frame_count):
        img = Image.new("RGB", (width, height), color=(24, 30, 44))
        draw = ImageDraw.Draw(img)
        # Gradiente rico para exercitar quantizacao e dithering entre Leve e Alta
        for y in range(0, height, 3):
            r = (40 + (y * 180) // height + idx * 3) % 256
            g = (70 + (y * 120) // height + (idx % 4) * 5) % 256
            b = (140 + (y * 90) // height) % 256
            draw.line([(0, y), (width, y)], fill=(r, g, b), width=3)

        # Elemento animado movendo a cada 2 quadros (tambem exercita deduplicacao)
        step = idx // 2
        bx = 30 + step * 35
        draw.rectangle([bx, 60, bx + 90, 150], fill=(239, 68, 68), outline=(255, 255, 255), width=3)
        draw.ellipse(
            [bx + 15, 165, bx + 75, 225],
            fill=(34, 197, 94),
            outline=(17, 24, 39),
            width=2,
        )
        try:
            manager.add_frame(session, img, timestamp_ms=idx * 67, duration_ms=67)
        finally:
            img.close()
    manager.save_manifest(session)
    return manager, session


def test_rnf03_light_profile_is_at_most_half_of_high_profile(tmp_path: Path) -> None:
    manager, session = _build_reference_recording(tmp_path, frame_count=20)
    encoder = GifEncoder()
    try:
        out_light = tmp_path / "out_light.gif"
        out_balanced = tmp_path / "out_balanced.gif"
        out_high = tmp_path / "out_high.gif"

        res_light = encoder.encode(session, out_light, ExportOptions("light"))
        res_balanced = encoder.encode(session, out_balanced, ExportOptions("balanced"))
        res_high = encoder.encode(session, out_high, ExportOptions("high"))

        assert not res_light.cancelled and not res_balanced.cancelled and not res_high.cancelled
        assert out_light.is_file() and out_balanced.is_file() and out_high.is_file()

        for path in (out_light, out_balanced, out_high):
            with Image.open(path) as gif:
                assert gif.format == "GIF"
                assert getattr(gif, "n_frames", 1) >= 1

        # RNF-03: perfil Leve <= 50% do perfil Alta
        assert res_light.size_bytes <= res_high.size_bytes * 0.50, (
            f"RNF-03 falhou: light={res_light.size_bytes}B vs high={res_high.size_bytes}B"
        )
        assert res_light.size_bytes < res_balanced.size_bytes < res_high.size_bytes
    finally:
        manager.cleanup_all_active()


def test_encoder_applies_fps_scale_overrides_timeline_and_annotations(tmp_path: Path) -> None:
    manager, session = _build_reference_recording(tmp_path, frame_count=12)
    try:
        timeline = TimelineState(session)
        timeline.set_trim(0, 6 * 67)  # reduz metade da gravacao

        annotations = AnnotationStore()
        annotations.add(
            AnnotationKind.RECT,
            x=10,
            y=10,
            x2=100,
            y2=80,
            color="#ffffff",
            full_gif=True,
        )

        encoder = GifEncoder()
        out_path = tmp_path / "override.gif"
        result = encoder.encode(
            session,
            out_path,
            ExportOptions(profile_id="balanced", fps_override=5, scale_override=0.50),
            timeline=timeline,
            annotations=annotations.items,
        )

        assert not result.cancelled
        assert result.width == 240
        assert result.height == 135
        assert out_path.is_file()
        with Image.open(out_path) as gif:
            assert gif.size == (240, 135)
            assert gif.format == "GIF"
    finally:
        manager.cleanup_all_active()


def test_encoder_cooperative_cancel_stops_and_leaves_no_partial_file(tmp_path: Path) -> None:
    manager, session = _build_reference_recording(tmp_path, frame_count=15)
    try:
        encoder = GifEncoder()
        cancel_event = threading.Event()
        progress_values: list[float] = []

        def _on_progress(value: float) -> None:
            progress_values.append(value)
            if len(progress_values) >= 2:
                cancel_event.set()

        out_path = tmp_path / "cancelled.gif"
        result = encoder.encode(
            session,
            out_path,
            ExportOptions("high"),
            cancel_event=cancel_event,
            on_progress=_on_progress,
        )

        assert result.cancelled is True
        assert result.output_path is None
        assert not out_path.exists()
        assert not out_path.with_name(out_path.name + ".tmp").exists()
        assert len(progress_values) == 2
    finally:
        manager.cleanup_all_active()


def test_editor_quality_panel_profiles_generation_cancel_and_retranslate(
    tk_root: object,
    isolated_config_dir: Path,
    tmp_path: Path,
) -> None:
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
        # Cria sessao dentro de temp_dir
        session = window.session_manager.create_session(width=160, height=90)
        for idx in range(6):
            img = Image.new("RGB", (160, 90), color=(idx * 40, 80, 140))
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

        # Estimativa inicial exibida em PT-BR
        assert "Tamanho estimado" in qp._size_lbl.cget("text")

        # Trocar perfil e overrides altera opcoes e estimativa
        qp.select_profile("light")
        qp.set_fps_override(8)
        qp.set_scale_override(0.50)
        assert ev.current_export_options() == ExportOptions(
            "light", fps_override=8, scale_override=0.50
        )

        # Gera GIF em background thread e drena fila via _encode_poll_tick
        assert ev.start_gif_generation() is True
        deadline = time.monotonic() + 5.0
        while ev.is_generating_gif and time.monotonic() < deadline:
            time.sleep(0.01)
        ev._encode_poll_tick()
        host.update()

        assert ev.last_encode_result is not None
        assert not ev.last_encode_result.cancelled
        assert ev.last_encode_result.width == 80
        assert "Tamanho gerado" in qp._size_lbl.cget("text")

        # Retranslate PT-BR -> EN imediato no QualityPanel
        window.select_language("English")
        host.update()
        assert qp.cget("text") == "GIF quality and size"
        assert qp._light_radio.cget("text") == "Light"
        assert qp._balanced_radio.cget("text") == "Balanced"
        assert qp._high_radio.cget("text") == "High"
        assert qp._generate_btn.cget("text") == "Generate GIF"
        assert qp._cancel_btn.cget("text") == "Cancel generation"
        assert "Generated size:" in qp._size_lbl.cget("text")

        # Fechamento limpa export_cache.gif e pasta de sessao sem orfaos (RNF-04)
        window.close()
        assert list(temp_dir.glob(f"{SESSION_DIR_PREFIX}*")) == []
    finally:
        if host.winfo_exists():
            window.close()


def test_editor_invalidates_last_encode_result_and_label_on_cut_and_annotation_edits(
    tk_root: object,
    isolated_config_dir: Path,
    tmp_path: Path,
) -> None:
    """Regressao B-012: cortes e anotacoes invalidam last_encode_result e voltam para estimado."""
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
        session = window.session_manager.create_session(width=120, height=80)
        for idx in range(6):
            img = Image.new("RGB", (120, 80), color=(idx * 40, 90, 160))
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

        def _generate_and_assert_generated() -> None:
            assert ev.start_gif_generation() is True
            deadline = time.monotonic() + 5.0
            while ev.is_generating_gif and time.monotonic() < deadline:
                time.sleep(0.01)
            ev._encode_poll_tick()
            host.update()
            assert ev.last_encode_result is not None
            assert "Tamanho gerado" in qp._size_lbl.cget("text")

        def _assert_invalidated() -> None:
            assert ev.last_encode_result is None
            assert "Tamanho estimado" in qp._size_lbl.cget("text")

        # 1. Cortes: trim, remover trecho, desfazer e restaurar original invalidam resultado
        _generate_and_assert_generated()
        assert ev.apply_trim(100, 600) is True
        _assert_invalidated()

        _generate_and_assert_generated()
        ev.set_cut_selection(200, 300)
        assert ev.remove_selected_segment() is True
        _assert_invalidated()

        _generate_and_assert_generated()
        assert ev.undo_cut() is True
        _assert_invalidated()

        _generate_and_assert_generated()
        assert ev.restore_original() is True
        _assert_invalidated()

        # 2. Anotacoes: adicionar texto/seta/retangulo, mover, redimensionar, propriedades, remover
        _generate_and_assert_generated()
        txt = ev.add_text_annotation("Nota")
        assert txt is not None
        _assert_invalidated()

        _generate_and_assert_generated()
        arrow = ev.add_arrow_annotation()
        assert arrow is not None
        _assert_invalidated()

        _generate_and_assert_generated()
        rect = ev.add_rect_annotation()
        assert rect is not None
        _assert_invalidated()

        # Apenas selecionar ou falhar validacao nao invalida resultado gerado
        _generate_and_assert_generated()
        ev.select_annotation(rect.id)
        assert ev.last_encode_result is not None
        assert "Tamanho gerado" in qp._size_lbl.cget("text")
        assert ev.add_text_annotation("   ") is None
        assert ev.last_encode_result is not None
        assert "Tamanho gerado" in qp._size_lbl.cget("text")

        assert ev.move_selected_annotation(10, 5) is not None
        _assert_invalidated()

        _generate_and_assert_generated()
        cur_rect = ev.annotation_store.get(rect.id)
        assert cur_rect is not None
        assert (
            ev.resize_selected_annotation(
                x=cur_rect.x,
                y=cur_rect.y,
                x2=cur_rect.x2 + 12,
                y2=cur_rect.y2 + 8,
            )
            is not None
        )
        _assert_invalidated()

        _generate_and_assert_generated()
        ev._ann_full_gif_var.set(False)
        ev._on_full_gif_toggled()
        ev._ann_start_var.set("0.1")
        ev._ann_end_var.set("0.4")
        assert ev.apply_annotation_properties() is True
        _assert_invalidated()

        _generate_and_assert_generated()
        assert ev.remove_selected_annotation() is True
        _assert_invalidated()

        # RNF-06: rotulo invalidado retraduz para Estimated size em ingles
        window.select_language("English")
        host.update()
        assert "Estimated size:" in qp._size_lbl.cget("text")
    finally:
        if host.winfo_exists():
            window.close()
    assert list(temp_dir.glob(f"{SESSION_DIR_PREFIX}*")) == []
