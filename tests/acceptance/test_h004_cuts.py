"""Testes de aceitacao da historia H-004 (RF-04, RNF-04 e RNF-06)."""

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
from PIL import Image

from litegif.app import create_app_context
from litegif.core.capture import CaptureTargetService, RecordingController
from litegif.core.i18n import SUPPORTED_LANGUAGES, locales_directory
from litegif.core.models import RecordingSession, Region
from litegif.core.session import SESSION_DIR_PREFIX, SessionManager
from litegif.core.timeline import CutRange
from litegif.platform.contracts import MonitorInfo, PermissionStatus, WindowInfo
from litegif.ui.main_window import MainWindow
from litegif.ui.widgets import canvas_x_from_ratio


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
    width: int = 120,
    height: int = 90,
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


def test_ct_h004_01_trim_start_end_updates_preview_and_duration(
    isolated_config_dir: Path,
    tmp_path: Path,
    tk_root: tk.Tk,
) -> None:
    """CT-H-004-01 (CA-1): marcadores de trim reproduzem so o trecho e atualizam duracao."""
    temp_dir = tmp_path / "sessions"
    temp_dir.mkdir()
    host, window, sm = _build_window(tk_root, isolated_config_dir, temp_dir)
    colors = [
        (200, 10, 10),
        (10, 200, 10),
        (10, 10, 200),
        (200, 200, 10),
        (200, 10, 200),
        (10, 200, 200),
    ]
    try:
        session = _create_colored_session(sm, colors, step_ms=200)
        window.open_editor_for_session(session)
        host.update_idletasks()
        ev = window.editor_view
        assert ev.playback is not None
        assert ev.timeline_state is not None

        assert ev.playback.total_duration_ms == 1200
        assert ev._time_lbl.cget("text") == "00:00.0 / 00:01.2"
        assert "6 quadros" in ev._summary_lbl.cget("text")

        # Move marcador de inicio para 200 ms (1/6) e fim para 1000 ms (5/6) via TimelineCanvas.
        ev.timeline.drag_trim_start_to_ratio(200 / 1200)
        ev.timeline.drag_trim_end_to_ratio(1000 / 1200)

        assert ev.timeline_state.trim_start_ms == 200
        assert ev.timeline_state.trim_end_ms == 1000
        assert [f.index for f in ev.timeline_state.active_frames()] == [2, 3, 4, 5]
        assert ev.playback.total_duration_ms == 800
        assert ev._time_lbl.cget("text") == "00:00.0 / 00:00.8"
        assert "4 quadros" in ev._summary_lbl.cget("text")
        assert ev._trim_lbl.cget("text") == "Trim: 00:00.2 – 00:01.0"

        # Reproducao em loop percorre apenas os quadros [2, 3, 4, 5] e volta ao quadro 2.
        ev.play()
        seen = [ev.playback.current_frame.index]  # type: ignore[union-attr]
        for _ in range(4):
            ev._on_playback_tick()
            assert ev.playback.current_frame is not None
            seen.append(ev.playback.current_frame.index)
        assert seen == [2, 3, 4, 5, 2]
        ev.pause()

        # Arraste de mouse no marcador de fim para 800 ms (deixando [2, 3, 4], 600 ms).
        width = ev.timeline._canvas_width()
        end_x = canvas_x_from_ratio(
            ev.timeline.trim_end_ratio, width, padding=ev.timeline.TRACK_PADDING
        )
        target_end_x = canvas_x_from_ratio(800 / 1200, width, padding=ev.timeline.TRACK_PADDING)
        ev.timeline._handle_press(SimpleNamespace(x=end_x))  # type: ignore[arg-type]
        ev.timeline._handle_motion(SimpleNamespace(x=target_end_x))  # type: ignore[arg-type]
        ev.timeline._handle_release(SimpleNamespace(x=target_end_x))  # type: ignore[arg-type]

        assert [f.index for f in ev.timeline_state.active_frames()] == [2, 3, 4]
        assert ev.playback.total_duration_ms == 600
        assert ev._time_lbl.cget("text").endswith("/ 00:00.6")

        # Seek antes do trim ou depois do trim faz clamp ao primeiro/ultimo quadro ativo.
        ev.seek_ratio(0.0)
        assert ev.playback.current_frame is not None
        assert ev.playback.current_frame.index == 2
        ev.seek_ratio(1.0)
        assert ev.playback.current_frame is not None
        assert ev.playback.current_frame.index == 4
    finally:
        window.close()
    assert _leftover_session_dirs(temp_dir) == []


def test_ct_h004_02_remove_middle_segment_skips_preview_and_export(
    isolated_config_dir: Path,
    tmp_path: Path,
    tk_root: tk.Tk,
) -> None:
    """CT-H-004-02 (CA-2): remover trecho do meio pula na pre-visualizacao e omite da exportacao."""
    temp_dir = tmp_path / "sessions"
    temp_dir.mkdir()
    host, window, sm = _build_window(tk_root, isolated_config_dir, temp_dir)
    colors = [(i * 40 % 255, 60, 180) for i in range(6)]
    try:
        session = _create_colored_session(sm, colors, step_ms=200)
        window.open_editor_for_session(session)
        host.update_idletasks()
        ev = window.editor_view
        assert ev.playback is not None
        assert ev.timeline_state is not None

        # Seleciona trecho [400, 800) (quadros 3 e 4) via botoes Inicio do trecho / Fim do trecho.
        ev.playback.seek_index(2)  # quadro 3 (400..600)
        ev.mark_cut_start()
        ev.playback.seek_index(3)  # quadro 4 (600..800)
        ev.mark_cut_end()
        assert ev._selection_lbl.cget("text") == "Trecho: 00:00.4 – 00:00.8"

        assert ev.remove_selected_segment() is True
        assert ev._selection_lbl.cget("text") == "Selecione um trecho para remover"

        # Exportacao (active_frames) e pre-visualizacao omitem quadros 3 e 4.
        assert [f.index for f in ev.timeline_state.active_frames()] == [1, 2, 5, 6]
        assert ev.playback.total_duration_ms == 800
        assert ev._time_lbl.cget("text").endswith("/ 00:00.8")
        assert "4 quadros" in ev._summary_lbl.cget("text")

        # Reproducao por ticks pula diretamente do quadro 2 para o quadro 5.
        ev.seek_ratio(0.0)
        ev.play()
        visited = [ev.playback.current_frame.index]  # type: ignore[union-attr]
        for _ in range(4):
            ev._on_playback_tick()
            assert ev.playback.current_frame is not None
            visited.append(ev.playback.current_frame.index)
        assert visited == [1, 2, 5, 6, 1]
        ev.pause()

        # Seek caindo no meio do corte (600 ms = 0.5) pula para o proximo quadro ativo (quadro 5).
        ev.seek_ratio(0.5)
        assert ev.playback.current_frame is not None
        assert ev.playback.current_frame.index == 5

        # Tambem suporta selecao por Shift+arraste na TimelineCanvas (remove q2: 200..400).
        width = ev.timeline._canvas_width()
        x_start = canvas_x_from_ratio(200 / 1200, width, padding=ev.timeline.TRACK_PADDING)
        x_end = canvas_x_from_ratio(400 / 1200, width, padding=ev.timeline.TRACK_PADDING)
        ev.timeline._handle_shift_press(SimpleNamespace(x=x_start))  # type: ignore[arg-type]
        ev.timeline._handle_shift_motion(SimpleNamespace(x=x_end))  # type: ignore[arg-type]
        ev.timeline._handle_release(SimpleNamespace(x=x_end))  # type: ignore[arg-type]

        assert ev.remove_selected_segment() is True
        assert [f.index for f in ev.timeline_state.active_frames()] == [1, 5, 6]
        assert ev.timeline_state.cut_ranges == (CutRange(200, 800),)
    finally:
        window.close()
    assert _leftover_session_dirs(temp_dir) == []


def test_ct_h004_03_multiple_overlapping_cuts_and_trim_clipping(
    isolated_config_dir: Path,
    tmp_path: Path,
    tk_root: tk.Tk,
) -> None:
    """CT-H-004-03 (Limites): multiplos cortes disjuntos/sobrepostos e trim recortando cortes."""
    temp_dir = tmp_path / "sessions"
    temp_dir.mkdir()
    _, window, sm = _build_window(tk_root, isolated_config_dir, temp_dir)
    colors = [(i * 30 % 255, 100, 150) for i in range(8)]
    try:
        session = _create_colored_session(sm, colors, step_ms=200)  # 1600 ms, quadros 1..8
        window.open_editor_for_session(session)
        ev = window.editor_view
        assert ev.playback is not None
        assert ev.timeline_state is not None

        # Dois cortes disjuntos: [200, 400) (q2) e [1000, 1200) (q6).
        ev.set_cut_selection(200, 400)
        assert ev.remove_selected_segment() is True
        ev.set_cut_selection(1000, 1200)
        assert ev.remove_selected_segment() is True
        assert ev.timeline_state.cut_ranges == (CutRange(200, 400), CutRange(1000, 1200))
        assert [f.index for f in ev.timeline_state.active_frames()] == [1, 3, 4, 5, 7, 8]

        # Corte sobreposto [300, 600) mescla com [200, 400) -> [200, 600) (remove q2 e q3).
        ev.set_cut_selection(300, 600)
        assert ev.remove_selected_segment() is True
        assert ev.timeline_state.cut_ranges == (CutRange(200, 600), CutRange(1000, 1200))
        assert [f.index for f in ev.timeline_state.active_frames()] == [1, 4, 5, 7, 8]

        # Trim [400, 1400) recorta o primeiro corte para [400, 600) e mantem [1000, 1200).
        assert ev.apply_trim(400, 1400) is True
        assert ev.timeline_state.cut_ranges == (CutRange(400, 600), CutRange(1000, 1200))
        assert [f.index for f in ev.timeline_state.active_frames()] == [4, 5, 7]
        assert ev.playback.total_duration_ms == 600

        # Seek dentro do segundo corte (1100 ms) pula para o quadro 7.
        ev.seek_ratio(1100 / 1600)
        assert ev.playback.current_frame is not None
        assert ev.playback.current_frame.index == 7
    finally:
        window.close()
    assert _leftover_session_dirs(temp_dir) == []


def test_ct_h004_04_undo_step_by_step_and_restore_original(
    isolated_config_dir: Path,
    tmp_path: Path,
    tk_root: tk.Tk,
) -> None:
    """CT-H-004-04 (CA-3): Desfazer passo a passo e Restaurar original recuperam cortes."""
    temp_dir = tmp_path / "sessions"
    temp_dir.mkdir()
    _, window, sm = _build_window(tk_root, isolated_config_dir, temp_dir)
    colors = [(20 * i, 120, 220) for i in range(6)]
    try:
        session = _create_colored_session(sm, colors, step_ms=200)  # 1200 ms
        window.open_editor_for_session(session)
        ev = window.editor_view
        assert ev.playback is not None
        assert ev.timeline_state is not None

        # Estado inicial: botoes Desfazer e Restaurar original desabilitados.
        assert ev._undo_btn.instate(["disabled"])
        assert ev._restore_btn.instate(["disabled"])

        # Passo 1: trim [200, 1000) -> [2, 3, 4, 5].
        assert ev.apply_trim(200, 1000) is True
        # Passo 2: corte [400, 600) -> [2, 4, 5].
        ev.set_cut_selection(400, 600)
        assert ev.remove_selected_segment() is True
        assert [f.index for f in ev.timeline_state.active_frames()] == [2, 4, 5]
        assert not ev._undo_btn.instate(["disabled"])
        assert not ev._restore_btn.instate(["disabled"])

        # Desfazer passo 2 -> volta quadro 3 ([2, 3, 4, 5], 800 ms).
        assert ev.undo_cut() is True
        assert [f.index for f in ev.timeline_state.active_frames()] == [2, 3, 4, 5]
        assert ev.playback.total_duration_ms == 800

        # Desfazer passo 1 -> volta gravacao completa ([1..6], 1200 ms).
        assert ev.undo_cut() is True
        assert [f.index for f in ev.timeline_state.active_frames()] == [1, 2, 3, 4, 5, 6]
        assert ev.playback.total_duration_ms == 1200
        assert ev._undo_btn.instate(["disabled"])
        assert ev._restore_btn.instate(["disabled"])
        assert ev.undo_cut() is False

        # Reaplica trim + corte e usa Restaurar original em um clique.
        assert ev.apply_trim(200, 1000) is True
        ev.set_cut_selection(600, 800)
        assert ev.remove_selected_segment() is True
        assert [f.index for f in ev.timeline_state.active_frames()] == [2, 3, 5]

        assert ev.restore_original() is True
        assert [f.index for f in ev.timeline_state.active_frames()] == [1, 2, 3, 4, 5, 6]
        assert ev.playback.total_duration_ms == 1200
        assert "6 quadros" in ev._summary_lbl.cget("text")
        assert ev._restore_btn.instate(["disabled"])

        # Mesmo a restauracao pode ser desfeita com Desfazer (historico preservado).
        assert ev.undo_cut() is True
        assert [f.index for f in ev.timeline_state.active_frames()] == [2, 3, 5]
    finally:
        window.close()
    assert _leftover_session_dirs(temp_dir) == []


def test_ct_h004_05_blocks_zero_content_and_allows_single_frame(
    isolated_config_dir: Path,
    tmp_path: Path,
    tk_root: tk.Tk,
) -> None:
    """CT-H-004-05 (CA-4): bloqueia corte com 0 quadros/duracao zero e permite manter 1 quadro."""
    temp_dir = tmp_path / "sessions"
    temp_dir.mkdir()
    host, window, sm = _build_window(tk_root, isolated_config_dir, temp_dir, system_locale="pt_BR")
    colors = [(250, 0, 0), (0, 250, 0), (0, 0, 250)]
    try:
        session = _create_colored_session(sm, colors, step_ms=200)  # 600 ms
        window.open_editor_for_session(session)
        host.update_idletasks()
        ev = window.editor_view
        assert ev.playback is not None
        assert ev.timeline_state is not None

        # 1) Trim igual ou cruzado (start >= end) bloqueado com mensagem localizada.
        assert ev.apply_trim(400, 400) is False
        assert window._error_key == "error.timeline.empty"
        assert "trecho válido" in window._error_lbl.cget("text")
        assert [f.index for f in ev.timeline_state.active_frames()] == [1, 2, 3]
        assert not ev.timeline_state.can_undo

        assert ev.apply_trim(500, 200) is False
        assert window._error_key == "error.timeline.empty"

        # 2) Arraste de inicio sobre fim faz snap de volta ao estado valido.
        width = ev.timeline._canvas_width()
        start_x = canvas_x_from_ratio(0.0, width, padding=ev.timeline.TRACK_PADDING)
        end_x = canvas_x_from_ratio(1.0, width, padding=ev.timeline.TRACK_PADDING)
        ev.timeline._handle_press(SimpleNamespace(x=start_x))  # type: ignore[arg-type]
        ev.timeline._handle_motion(SimpleNamespace(x=end_x))  # type: ignore[arg-type]
        ev.timeline._handle_release(SimpleNamespace(x=end_x))  # type: ignore[arg-type]
        assert window._error_key == "error.timeline.empty"
        assert ev.timeline.trim_start_ratio == pytest.approx(0.0)
        assert ev.timeline.trim_end_ratio == pytest.approx(1.0)

        # 3) Remover trecho cobrindo toda a gravacao e bloqueado.
        ev.set_cut_selection(0, 600)
        assert ev.remove_selected_segment() is False
        assert window._error_key == "error.timeline.empty"
        assert ev.playback.frame_count == 3

        # 4) Deixar exatamente 1 quadro ativo (quadro 2: [200, 400)) e permitido e limpa erro.
        assert ev.apply_trim(200, 400) is True
        assert window._error_key is None
        assert [f.index for f in ev.timeline_state.active_frames()] == [2]
        assert ev.playback.total_duration_ms == 200

        # 5) Tentar remover o ultimo quadro restante e bloqueado preservando o quadro 2.
        ev.set_cut_selection(200, 400)
        assert ev.remove_selected_segment() is False
        assert window._error_key == "error.timeline.empty"
        assert [f.index for f in ev.timeline_state.active_frames()] == [2]
    finally:
        window.close()
    assert _leftover_session_dirs(temp_dir) == []


def test_ct_h004_06_single_frame_recording_and_invalid_selections(
    isolated_config_dir: Path,
    tmp_path: Path,
    tk_root: tk.Tk,
) -> None:
    """CT-H-004-06 (Limites/Erro): gravacao de 1 quadro e selecoes vazias/ausentes/invertidas."""
    temp_dir = tmp_path / "sessions"
    temp_dir.mkdir()
    _, window, sm = _build_window(tk_root, isolated_config_dir, temp_dir)
    try:
        session = _create_colored_session(sm, [(80, 160, 240)], step_ms=200)
        window.open_editor_for_session(session)
        ev = window.editor_view
        assert ev.playback is not None
        assert ev.timeline_state is not None

        # Remover trecho sem selecao previa reporta erro de selecao invalida.
        assert ev.remove_selected_segment() is False
        assert window._error_key == "error.timeline.invalid_selection"

        # Selecao vazia (start == end) reporta erro de selecao invalida.
        ev.set_cut_selection(100, 100)
        assert ev.remove_selected_segment() is False
        assert window._error_key == "error.timeline.invalid_selection"

        # Remover todo o unico quadro [0, 200) e bloqueado com error.timeline.empty.
        ev.mark_cut_start()
        ev.mark_cut_end()
        assert ev.remove_selected_segment() is False
        assert window._error_key == "error.timeline.empty"
        assert ev.playback.frame_count == 1

        # Selecao invertida (150, 50) e normalizada e corte parcial deixa 100 ms validos.
        ev.set_cut_selection(150, 50)
        assert ev.remove_selected_segment() is True
        assert window._error_key is None
        assert ev.playback.frame_count == 1
        assert ev.playback.total_duration_ms == 100
        assert ev.timeline_state.cut_ranges == (CutRange(50, 150),)
    finally:
        window.close()
    assert _leftover_session_dirs(temp_dir) == []


def test_ct_h004_07_non_destructive_disk_and_temp_cleanup(
    isolated_config_dir: Path,
    tmp_path: Path,
    tk_root: tk.Tk,
) -> None:
    """CT-H-004-07 (RNF-04): cortes nao alteram PNGs em disco; descarte/fechamento limpa tudo."""
    temp_dir = tmp_path / "sessions"
    temp_dir.mkdir()
    _, window, sm = _build_window(
        tk_root,
        isolated_config_dir,
        temp_dir,
        confirm_discard=lambda _t, _m: True,
    )
    colors = [(10, 20, 30), (40, 50, 60), (70, 80, 90), (100, 110, 120), (130, 140, 150)]
    try:
        session = _create_colored_session(sm, colors, step_ms=200)
        before_hashes = _hash_pngs(session)
        before_frame_count = len(session.frames)
        assert len(before_hashes) == 5

        window.open_editor_for_session(session)
        ev = window.editor_view
        assert ev.apply_trim(200, 800) is True
        ev.set_cut_selection(400, 600)
        assert ev.remove_selected_segment() is True

        # Mesmo apos trim e corte, todos os PNGs e session.frames originais permanecem intactos.
        assert _hash_pngs(session) == before_hashes
        assert len(session.frames) == before_frame_count

        assert ev.undo_cut() is True
        assert ev.restore_original() is True
        assert _hash_pngs(session) == before_hashes

        # Descartar confirmado remove pasta temporaria e zera estado da EditorView.
        assert ev.request_discard() is True
        assert ev.playback is None
        assert _leftover_session_dirs(temp_dir) == []
    finally:
        window.close()
    assert _leftover_session_dirs(temp_dir) == []


def test_ct_h004_08_live_language_switch_for_cuts_and_errors(
    isolated_config_dir: Path,
    tmp_path: Path,
    tk_root: tk.Tk,
) -> None:
    """CT-H-004-08 (RF-04 / RF-08 / RNF-06): troca PT-BR/EN atualiza painel de cortes e erros."""
    temp_dir = tmp_path / "sessions"
    temp_dir.mkdir()
    host, window, sm = _build_window(tk_root, isolated_config_dir, temp_dir, system_locale="pt_BR")
    try:
        session = _create_colored_session(
            sm, [(10, 10, 10), (20, 20, 20), (30, 30, 30)], step_ms=200
        )
        window.open_editor_for_session(session)
        ev = window.editor_view

        ev.set_cut_selection(200, 400)
        # Dispara erro de corte vazio para validar retraducao ao vivo do banner de erro.
        assert ev.apply_trim(300, 300) is False

        assert ev._cut_frame.cget("text") == "Cortes"
        assert ev._mark_start_btn.cget("text") == "Início do trecho"
        assert ev._mark_end_btn.cget("text") == "Fim do trecho"
        assert ev._remove_seg_btn.cget("text") == "Remover trecho"
        assert ev._undo_btn.cget("text") == "Desfazer"
        assert ev._restore_btn.cget("text") == "Restaurar original"
        assert ev._selection_lbl.cget("text") == "Trecho: 00:00.2 – 00:00.4"
        assert ev._trim_lbl.cget("text") == "Trim: 00:00.0 – 00:00.6"
        assert "trecho válido" in window._error_lbl.cget("text")

        # Troca ao vivo para English.
        window.select_language("English")
        host.update()

        assert ev._cut_frame.cget("text") == "Cuts"
        assert ev._mark_start_btn.cget("text") == "Mark cut start"
        assert ev._mark_end_btn.cget("text") == "Mark cut end"
        assert ev._remove_seg_btn.cget("text") == "Remove segment"
        assert ev._undo_btn.cget("text") == "Undo"
        assert ev._restore_btn.cget("text") == "Restore original"
        assert ev._selection_lbl.cget("text") == "Segment: 00:00.2 – 00:00.4"
        assert ev._trim_lbl.cget("text") == "Trim: 00:00.0 – 00:00.6"
        assert "valid segment" in window._error_lbl.cget("text")

        # Volta para Portugues (Brasil).
        window.select_language("Português (Brasil)")
        host.update()
        assert ev._cut_frame.cget("text") == "Cortes"
        assert ev._remove_seg_btn.cget("text") == "Remover trecho"
    finally:
        window.close()
    assert _leftover_session_dirs(temp_dir) == []


def test_ct_h004_09_rnf06_cuts_i18n_parity() -> None:
    """CT-H-004-09 (RNF-06): paridade 100% pt-BR/en nas chaves de cortes e erros de timeline."""
    loc_dir = locales_directory()
    catalogs = {
        lang: json.loads((loc_dir / f"{lang}.json").read_text(encoding="utf-8"))
        for lang in SUPPORTED_LANGUAGES
    }
    pt_br = catalogs["pt-BR"]
    en = catalogs["en"]

    assert set(pt_br.keys()) == set(en.keys())
    required_keys = {
        "editor.action.undo",
        "editor.action.restore",
        "editor.action.remove_segment",
        "editor.cut.section",
        "editor.cut.mark_start",
        "editor.cut.mark_end",
        "editor.cut.selection_none",
        "editor.cut.selection_range",
        "editor.cut.trim_info",
        "error.timeline.empty",
        "error.timeline.invalid_selection",
    }
    assert required_keys.issubset(pt_br.keys())
    for key in required_keys:
        assert pt_br[key].strip()
        assert en[key].strip()
        assert _placeholders(pt_br[key]) == _placeholders(en[key])


def test_ct_b005_01_shift_release_before_mouse_keeps_selection_and_clears_anchor(
    isolated_config_dir: Path,
    tmp_path: Path,
    tk_root: tk.Tk,
) -> None:
    """CT-B-005-01 (B-005): soltar Shift antes do mouse estende selecao sem seek nem ancora."""
    temp_dir = tmp_path / "sessions"
    temp_dir.mkdir()
    host, window, sm = _build_window(tk_root, isolated_config_dir, temp_dir)
    colors = [(i * 40 % 255, 80, 160) for i in range(6)]
    try:
        session = _create_colored_session(sm, colors, step_ms=200)  # 1200 ms, quadros 1..6
        window.open_editor_for_session(session)
        host.update_idletasks()
        ev = window.editor_view
        assert ev.playback is not None
        assert ev.timeline_state is not None

        width = ev.timeline._canvas_width()
        x_start = canvas_x_from_ratio(800 / 1200, width, padding=ev.timeline.TRACK_PADDING)
        x_end = canvas_x_from_ratio(400 / 1200, width, padding=ev.timeline.TRACK_PADDING)

        # Shift+press em 800ms, solta Shift e arrasta para esquerda ate 400ms, depois release.
        ev.timeline._handle_shift_press(SimpleNamespace(x=x_start))  # type: ignore[arg-type]
        ev.timeline._handle_motion(SimpleNamespace(x=x_end))  # type: ignore[arg-type]
        ev.timeline._handle_release(SimpleNamespace(x=x_end))  # type: ignore[arg-type]

        assert ev.playback.current_index == 0
        assert ev.timeline._sel_anchor_ratio is None
        assert (ev._cut_sel_start_ms, ev._cut_sel_end_ms) == (400, 800)

        # Remover o trecho selecionado omite quadros 3 e 4 ([400, 800)).
        assert ev.remove_selected_segment() is True
        assert [f.index for f in ev.timeline_state.active_frames()] == [1, 2, 5, 6]
    finally:
        window.close()
    assert _leftover_session_dirs(temp_dir) == []
