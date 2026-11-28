"""Testes unitarios do SessionManager (H-002 T1 / ADR-002 / RNF-04)."""

from __future__ import annotations

from pathlib import Path

import pytest
from PIL import Image

from litegif.core.errors import LiteGifError
from litegif.core.session import SESSION_DIR_PREFIX, SessionManager


def test_session_create_add_frames_manifest_and_load(tmp_path: Path) -> None:
    manager = SessionManager(base_temp_dir=tmp_path)
    session = manager.create_session(width=320, height=240)

    assert session.session_dir.exists()
    assert session.session_dir.name.startswith(SESSION_DIR_PREFIX)
    assert session.frames_dir.is_dir()
    assert session.manifest_path.is_file()

    img1 = Image.new("RGB", (320, 240), color=(255, 0, 0))
    img2 = Image.new("RGB", (320, 240), color=(0, 255, 0))
    f1 = manager.add_frame(session, img1, timestamp_ms=0, duration_ms=67)
    f2 = manager.add_frame(session, img2, timestamp_ms=120, duration_ms=80)
    manager.save_manifest(session)

    assert f1.index == 1
    assert f2.index == 2
    assert session.frames[0].duration_ms == 120
    assert session.frames[1].duration_ms == 80
    assert session.total_duration_ms == 200
    assert session.frame_path(f1).is_file()
    assert session.frame_path(f2).is_file()

    loaded = manager.load_session(session.session_dir)
    assert loaded.session_id == session.session_id
    assert loaded.frame_count == 2
    assert loaded.frames[0].duration_ms == 120
    assert loaded.frames[1].timestamp_ms == 120

    assert manager.cleanup_session(session) is True
    assert not session.session_dir.exists()
    assert manager.active_session_ids == ()


def test_cleanup_orphan_sessions_removes_only_inactive_prefixed_dirs(tmp_path: Path) -> None:
    orphan = tmp_path / f"{SESSION_DIR_PREFIX}old123"
    (orphan / "frames").mkdir(parents=True)
    (orphan / "frames" / "000001.png").write_bytes(b"fake")

    unrelated = tmp_path / "other-app-dir"
    unrelated.mkdir()

    manager = SessionManager(base_temp_dir=tmp_path)
    active = manager.create_session(width=100, height=100)

    removed = manager.cleanup_orphan_sessions()
    assert removed == 1
    assert not orphan.exists()
    assert active.session_dir.exists()
    assert unrelated.exists()

    assert manager.cleanup_all_active() == 1
    assert not active.session_dir.exists()
    assert unrelated.exists()


def test_cleanup_refuses_non_session_directory(tmp_path: Path) -> None:
    safe_dir = tmp_path / "do-not-delete"
    safe_dir.mkdir()
    manager = SessionManager(base_temp_dir=tmp_path)

    assert manager.cleanup_session(safe_dir) is False
    assert safe_dir.exists()


def test_add_frame_disk_error_raises_litegif_error(
    tmp_path: Path,
    monkeypatch: pytest.MonkeyPatch,
) -> None:
    manager = SessionManager(base_temp_dir=tmp_path)
    session = manager.create_session(width=64, height=64)
    img = Image.new("RGB", (64, 64))

    def _disk_full(*_args: object, **_kwargs: object) -> None:
        raise OSError("No space left on device")

    monkeypatch.setattr(img, "save", _disk_full)

    with pytest.raises(LiteGifError) as exc_info:
        manager.add_frame(session, img, timestamp_ms=0)
    assert exc_info.value.code == "error.recording.disk_failed"
    assert "No space left on device" in str(exc_info.value.params["reason"])
    assert session.frame_count == 0
    manager.cleanup_all_active()


def test_cleanup_refuses_prefixed_directory_outside_base_temp_dir(tmp_path: Path) -> None:
    base_dir = tmp_path / "base"
    base_dir.mkdir()
    outside = tmp_path / f"{SESSION_DIR_PREFIX}outside"
    outside.mkdir()

    manager = SessionManager(base_temp_dir=base_dir)
    assert manager.cleanup_session(outside) is False
    assert outside.exists()
