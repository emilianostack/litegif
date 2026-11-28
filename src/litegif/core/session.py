"""Gerenciamento de sessoes temporarias em disco e limpeza garantida (ADR-002)."""

from __future__ import annotations

import json
import logging
import shutil
import tempfile
import threading
import uuid
from datetime import UTC, datetime
from pathlib import Path

from PIL import Image

from litegif.core.errors import LiteGifError
from litegif.core.models import FrameInfo, RecordingSession

logger = logging.getLogger(__name__)

SESSION_DIR_PREFIX = "litegif-session-"
MANIFEST_FILENAME = "manifest.json"
FRAMES_DIRNAME = "frames"
PNG_FAST_COMPRESS_LEVEL = 1
DEFAULT_FRAME_DURATION_MS = 67


class SessionManager:
    """Cria, grava quadros, persiste manifestos e remove sessoes temporarias em disco."""

    def __init__(self, base_temp_dir: Path | None = None) -> None:
        self._base_temp_dir = Path(base_temp_dir) if base_temp_dir is not None else Path(
            tempfile.gettempdir()
        )
        self._active_sessions: dict[str, RecordingSession] = {}
        self._lock = threading.Lock()

    @property
    def base_temp_dir(self) -> Path:
        return self._base_temp_dir

    @property
    def active_session_ids(self) -> tuple[str, ...]:
        with self._lock:
            return tuple(self._active_sessions.keys())

    def create_session(self, width: int, height: int) -> RecordingSession:
        """Cria um novo diretorio temporario de sessao com subpasta frames/ e manifest.json."""
        session_id = uuid.uuid4().hex[:12]
        session_dir = self._base_temp_dir / f"{SESSION_DIR_PREFIX}{session_id}"
        frames_dir = session_dir / FRAMES_DIRNAME
        try:
            frames_dir.mkdir(parents=True, exist_ok=False)
        except OSError as exc:
            logger.warning("Erro ao criar pasta temporaria de sessao: %s", exc)
            raise LiteGifError("error.recording.disk_failed", reason=str(exc)) from exc

        session = RecordingSession(
            session_id=session_id,
            session_dir=session_dir,
            width=width,
            height=height,
            created_at=datetime.now(UTC).isoformat(),
            frames=[],
        )
        with self._lock:
            self._active_sessions[session_id] = session

        try:
            self.save_manifest(session)
        except Exception:
            self.cleanup_session(session)
            raise
        return session

    def add_frame(
        self,
        session: RecordingSession,
        image: Image.Image,
        timestamp_ms: int,
        duration_ms: int = DEFAULT_FRAME_DURATION_MS,
    ) -> FrameInfo:
        """Salva um quadro PNG em disco (compressao rapida nivel 1) e registra na sessao."""
        index = len(session.frames) + 1
        rel_file = f"{FRAMES_DIRNAME}/{index:06d}.png"
        target_path = session.session_dir / rel_file

        try:
            image.save(target_path, format="PNG", compress_level=PNG_FAST_COMPRESS_LEVEL)
        except OSError as exc:
            logger.warning("Erro ao gravar quadro %d em disco: %s", index, exc)
            try:
                target_path.unlink(missing_ok=True)
            except OSError:
                pass
            raise LiteGifError("error.recording.disk_failed", reason=str(exc)) from exc

        if session.frames:
            prev = session.frames[-1]
            computed_prev_duration = max(1, timestamp_ms - prev.timestamp_ms)
            session.frames[-1] = FrameInfo(
                index=prev.index,
                file=prev.file,
                timestamp_ms=prev.timestamp_ms,
                duration_ms=computed_prev_duration,
                width=prev.width,
                height=prev.height,
            )

        frame = FrameInfo(
            index=index,
            file=rel_file,
            timestamp_ms=max(0, int(timestamp_ms)),
            duration_ms=max(1, int(duration_ms)),
            width=image.width,
            height=image.height,
        )
        session.frames.append(frame)
        return frame

    def save_manifest(self, session: RecordingSession) -> Path:
        """Grava manifest.json de forma atomica na pasta da sessao."""
        payload = {
            "session_id": session.session_id,
            "width": session.width,
            "height": session.height,
            "created_at": session.created_at,
            "frames": [
                {
                    "index": f.index,
                    "file": f.file,
                    "timestamp_ms": f.timestamp_ms,
                    "duration_ms": f.duration_ms,
                    "width": f.width,
                    "height": f.height,
                }
                for f in session.frames
            ],
        }
        manifest_path = session.manifest_path
        tmp_path = manifest_path.with_suffix(".json.tmp")
        try:
            tmp_path.write_text(
                json.dumps(payload, ensure_ascii=False, indent=2) + "\n",
                encoding="utf-8",
            )
            tmp_path.replace(manifest_path)
        except OSError as exc:
            logger.warning("Erro ao gravar manifest.json: %s", exc)
            try:
                tmp_path.unlink(missing_ok=True)
            except OSError:
                pass
            raise LiteGifError("error.recording.disk_failed", reason=str(exc)) from exc
        return manifest_path

    def load_session(self, session_dir: Path) -> RecordingSession:
        """Carrega uma sessao gravada a partir do seu manifest.json."""
        manifest_path = session_dir / MANIFEST_FILENAME
        raw = json.loads(manifest_path.read_text(encoding="utf-8"))
        frames = [
            FrameInfo(
                index=int(item["index"]),
                file=str(item["file"]),
                timestamp_ms=int(item["timestamp_ms"]),
                duration_ms=int(item["duration_ms"]),
                width=int(item["width"]),
                height=int(item["height"]),
            )
            for item in raw.get("frames", [])
        ]
        return RecordingSession(
            session_id=str(raw["session_id"]),
            session_dir=session_dir,
            width=int(raw["width"]),
            height=int(raw["height"]),
            created_at=str(raw["created_at"]),
            frames=frames,
        )

    def cleanup_session(self, session_or_dir: RecordingSession | Path) -> bool:
        """Apaga de forma segura o diretorio temporario de uma sessao."""
        if isinstance(session_or_dir, RecordingSession):
            session_dir = session_or_dir.session_dir
            session_id = session_or_dir.session_id
        else:
            session_dir = Path(session_or_dir)
            session_id = (
                session_dir.name.removeprefix(SESSION_DIR_PREFIX)
                if session_dir.name.startswith(SESSION_DIR_PREFIX)
                else ""
            )

        with self._lock:
            if session_id:
                self._active_sessions.pop(session_id, None)

        if not session_dir.name.startswith(SESSION_DIR_PREFIX):
            logger.warning(
                "Recusada limpeza de diretorio fora do prefixo de sessao: %s",
                session_dir,
            )
            return False

        try:
            base_resolved = self._base_temp_dir.resolve()
            target_resolved = session_dir.resolve()
        except OSError:
            return False
        if not target_resolved.is_relative_to(base_resolved) or target_resolved == base_resolved:
            logger.warning(
                "Recusada limpeza de diretorio fora de base_temp_dir: %s",
                session_dir,
            )
            return False

        if not session_dir.exists():
            return False

        try:
            shutil.rmtree(session_dir)
            return True
        except OSError:
            logger.warning("Falha ao remover diretorio temporario %s", session_dir, exc_info=True)
            return False

    def cleanup_all_active(self) -> int:
        """Remove todas as sessoes ativas gerenciadas por esta instancia."""
        with self._lock:
            sessions = list(self._active_sessions.values())
            self._active_sessions.clear()
        removed = 0
        for session in sessions:
            if self.cleanup_session(session):
                removed += 1
        return removed

    def cleanup_orphan_sessions(self) -> int:
        """Remove pastas litegif-session-* orfas deixadas por execucoes anteriores."""
        if not self._base_temp_dir.exists():
            return 0
        with self._lock:
            active_dirs = {s.session_dir.resolve() for s in self._active_sessions.values()}

        removed = 0
        try:
            entries = list(self._base_temp_dir.iterdir())
        except OSError:
            return 0

        for entry in entries:
            if not entry.is_dir() or not entry.name.startswith(SESSION_DIR_PREFIX):
                continue
            try:
                resolved = entry.resolve()
            except OSError:
                continue
            if resolved in active_dirs:
                continue
            if self.cleanup_session(entry):
                removed += 1
        return removed
