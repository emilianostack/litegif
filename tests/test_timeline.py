"""Testes unitarios de TimelineState e CutRange (H-004 T1 e T2)."""

from __future__ import annotations

from pathlib import Path

import pytest
from PIL import Image

from litegif.core.errors import LiteGifError
from litegif.core.models import RecordingSession
from litegif.core.session import SessionManager
from litegif.core.timeline import CutRange, TimelineState, merge_cut_ranges


def _make_session(
    tmp_path: Path,
    frame_count: int = 6,
    *,
    step_ms: int = 200,
) -> tuple[SessionManager, RecordingSession]:
    manager = SessionManager(base_temp_dir=tmp_path)
    session = manager.create_session(width=80, height=60)
    for idx in range(frame_count):
        img = Image.new("RGB", (80, 60), color=(idx * 30 % 256, 80, 140))
        try:
            manager.add_frame(session, img, timestamp_ms=idx * step_ms, duration_ms=step_ms)
        finally:
            img.close()
    manager.save_manifest(session)
    return manager, session


def test_cut_range_validation_and_merge() -> None:
    assert CutRange(100, 100).is_empty
    with pytest.raises(ValueError):
        CutRange(-1, 10)
    with pytest.raises(ValueError):
        CutRange(200, 100)

    merged = merge_cut_ranges(
        [
            CutRange(400, 600),
            CutRange(100, 300),
            CutRange(250, 450),
            CutRange(700, 700),
            CutRange(800, 900),
            CutRange(600, 650),
        ]
    )
    assert merged == (CutRange(100, 650), CutRange(800, 900))


def test_trim_start_and_end_updates_active_frames_and_duration(tmp_path: Path) -> None:
    manager, session = _make_session(tmp_path, frame_count=6, step_ms=200)
    try:
        tl = TimelineState(session)
        assert tl.original_duration_ms == 1200
        assert tl.effective_duration_ms == 1200
        assert tl.active_frame_count == 6
        assert not tl.has_edits

        tl.set_trim(200, 1000)
        assert tl.has_edits
        assert tl.trim_start_ms == 200
        assert tl.trim_end_ms == 1000
        assert [f.index for f in tl.active_frames()] == [2, 3, 4, 5]
        assert tl.effective_duration_ms == 800

        # Arquivos originais em disco permanecem 100% intactos (nao destrutivo)
        assert len(list(session.frames_dir.glob("*.png"))) == 6
    finally:
        manager.cleanup_all_active()


def test_middle_cuts_merge_and_skip_removed_frames(tmp_path: Path) -> None:
    manager, session = _make_session(tmp_path, frame_count=6, step_ms=200)
    try:
        tl = TimelineState(session)
        # Remove quadro 2 (200..400) e depois sobrepoe removendo quadro 3 (350..600)
        tl.add_cut_range(200, 400)
        assert [f.index for f in tl.active_frames()] == [1, 3, 4, 5, 6]
        assert tl.effective_duration_ms == 1000

        tl.add_cut_range(350, 600)
        assert tl.cut_ranges == (CutRange(200, 600),)
        assert [f.index for f in tl.active_frames()] == [1, 4, 5, 6]
        assert tl.effective_duration_ms == 800

        # Segundo corte disjunto no meio (quadro 5: 800..1000)
        tl.add_cut_range(800, 1000)
        assert tl.cut_ranges == (CutRange(200, 600), CutRange(800, 1000))
        assert [f.index for f in tl.active_frames()] == [1, 4, 6]
        assert tl.effective_duration_ms == 600
    finally:
        manager.cleanup_all_active()


def test_undo_and_restore_original_recover_all_frames(tmp_path: Path) -> None:
    manager, session = _make_session(tmp_path, frame_count=5, step_ms=200)
    try:
        tl = TimelineState(session)
        assert tl.undo() is False
        assert tl.restore_original() is False

        tl.set_trim(200, 1000)  # [2, 3, 4, 5]
        tl.add_cut_range(400, 600)  # [2, 4, 5]
        assert [f.index for f in tl.active_frames()] == [2, 4, 5]
        assert tl.can_undo is True

        # Desfazer passo a passo
        assert tl.undo() is True
        assert [f.index for f in tl.active_frames()] == [2, 3, 4, 5]

        # Reaplica corte e testa Restaurar original
        tl.add_cut_range(600, 800)
        assert [f.index for f in tl.active_frames()] == [2, 3, 5]
        assert tl.restore_original() is True
        assert not tl.has_edits
        assert [f.index for f in tl.active_frames()] == [1, 2, 3, 4, 5]
        assert tl.effective_duration_ms == 1000
    finally:
        manager.cleanup_all_active()


def test_blocks_removing_all_content_but_allows_leaving_one_frame(tmp_path: Path) -> None:
    manager, session = _make_session(tmp_path, frame_count=3, step_ms=200)
    try:
        tl = TimelineState(session)

        # Bloqueia trim deixando duracao zero
        with pytest.raises(LiteGifError) as exc_trim:
            tl.set_trim(400, 400)
        assert exc_trim.value.code == "error.timeline.empty"
        assert tl.active_frame_count == 3

        # Bloqueia corte removendo toda a gravacao
        with pytest.raises(LiteGifError) as exc_cut:
            tl.add_cut_range(0, 600)
        assert exc_cut.value.code == "error.timeline.empty"
        assert tl.active_frame_count == 3
        assert not tl.can_undo

        # Permite deixar exatamente 1 quadro ativo
        tl.set_trim(200, 400)
        assert [f.index for f in tl.active_frames()] == [2]
        assert tl.effective_duration_ms == 200

        # Tentar remover o unico quadro restante e bloqueado mantendo estado valido
        with pytest.raises(LiteGifError) as exc_last:
            tl.add_cut_range(200, 400)
        assert exc_last.value.code == "error.timeline.empty"
        assert [f.index for f in tl.active_frames()] == [2]
    finally:
        manager.cleanup_all_active()


def test_single_frame_recording_blocks_full_cut(tmp_path: Path) -> None:
    manager, session = _make_session(tmp_path, frame_count=1, step_ms=100)
    try:
        tl = TimelineState(session)
        with pytest.raises(LiteGifError) as exc:
            tl.add_cut_range(0, 100)
        assert exc.value.code == "error.timeline.empty"
        assert tl.active_frame_count == 1
    finally:
        manager.cleanup_all_active()
