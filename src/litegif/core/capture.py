"""Servicos de selecao de alvo e controlador de gravacao de tela (H-001 e H-002)."""

from __future__ import annotations

import logging
import threading
import time
from collections.abc import Callable

from litegif.core.errors import LiteGifError
from litegif.core.models import (
    MIN_CAPTURE_DIMENSION,
    CaptureMode,
    CaptureTarget,
    RecordingSession,
    RecordingState,
    Region,
)
from litegif.core.session import SessionManager
from litegif.platform.contracts import (
    MonitorInfo,
    PermissionChecker,
    PermissionStatus,
    ScreenCapturer,
    WindowInfo,
    WindowProvider,
)
from litegif.platform.factory import PlatformAdapters, create_platform_adapters

logger = logging.getLogger(__name__)

DEFAULT_COUNTDOWN_SECONDS = 3
DEFAULT_CAPTURE_FPS = 15


def validate_region(region: Region) -> Region:
    """Valida se a regiao atende ao minimo de 16x16 pixels."""
    if not region.is_valid():
        raise LiteGifError("error.area.too_small", min_px=MIN_CAPTURE_DIMENSION)
    return region


class CaptureTargetService:
    """Gerencia modo de captura, listagem de alvos, validacao e permissoes."""

    def __init__(
        self,
        *,
        screen_capturer: ScreenCapturer,
        window_provider: WindowProvider,
        permission_checker: PermissionChecker,
    ) -> None:
        self._screen_capturer = screen_capturer
        self._window_provider = window_provider
        self._permission_checker = permission_checker
        self._mode: CaptureMode = CaptureMode.AREA
        self._target: CaptureTarget | None = None

    @classmethod
    def from_platform(cls, adapters: PlatformAdapters | None = None) -> CaptureTargetService:
        """Cria o servico usando os adaptadores do SO atual."""
        resolved = adapters or create_platform_adapters()
        return cls(
            screen_capturer=resolved.screen_capturer,
            window_provider=resolved.window_provider,
            permission_checker=resolved.permission_checker,
        )

    @property
    def screen_capturer(self) -> ScreenCapturer:
        return self._screen_capturer

    @property
    def mode(self) -> CaptureMode:
        return self._mode

    @property
    def current_target(self) -> CaptureTarget | None:
        return self._target

    def set_mode(self, mode: CaptureMode) -> None:
        if mode != self._mode:
            self._mode = mode
            self._target = None

    def clear_target(self) -> None:
        self._target = None

    def check_permission(self) -> PermissionStatus:
        return self._permission_checker.check_screen_recording()

    def ensure_permission(self) -> None:
        status = self.check_permission()
        if not status.granted:
            raise LiteGifError(status.message_key or "error.permission.screen_recording")

    def list_monitors(self) -> list[MonitorInfo]:
        return self._screen_capturer.list_monitors()

    def list_windows(self) -> list[WindowInfo]:
        return self._window_provider.list_windows()

    def virtual_desktop_bounds(self) -> Region:
        """Retorna os limites do desktop virtual para posicionar o overlay de recorte."""
        if hasattr(self._screen_capturer, "virtual_desktop_region"):
            try:
                return self._screen_capturer.virtual_desktop_region()
            except LiteGifError:
                pass
        monitors = self.list_monitors()
        if not monitors:
            return Region(0, 0, 1280, 720)
        left = min(m.region.left for m in monitors)
        top = min(m.region.top for m in monitors)
        right = max(m.region.left + m.region.width for m in monitors)
        bottom = max(m.region.top + m.region.height for m in monitors)
        return Region(left=left, top=top, width=right - left, height=bottom - top)

    def select_area(self, region: Region) -> CaptureTarget:
        """Seleciona uma area recortada, validando o tamanho minimo de 16x16 px."""
        validate_region(region)
        self._mode = CaptureMode.AREA
        self._target = CaptureTarget(
            mode=CaptureMode.AREA,
            region=region,
            label=f"{region.width}x{region.height}",
        )
        return self._target

    def select_window(self, window: WindowInfo) -> CaptureTarget:
        """Seleciona uma janela aberta como alvo da gravacao."""
        validate_region(window.region)
        self._mode = CaptureMode.WINDOW
        self._target = CaptureTarget(
            mode=CaptureMode.WINDOW,
            region=window.region,
            label=window.title,
            window_id=window.id,
        )
        return self._target

    def select_monitor(self, monitor: MonitorInfo) -> CaptureTarget:
        """Seleciona um monitor inteiro como alvo da gravacao."""
        validate_region(monitor.region)
        self._mode = CaptureMode.SCREEN
        self._target = CaptureTarget(
            mode=CaptureMode.SCREEN,
            region=monitor.region,
            label=monitor.name,
            monitor_id=monitor.id,
        )
        return self._target

    def validate_ready_to_record(self) -> CaptureTarget:
        """Valida permissao do SO e alvo valido antes de iniciar a gravacao."""
        self.ensure_permission()
        if self._target is None:
            raise LiteGifError("error.capture.no_target")
        validate_region(self._target.region)
        return self._target


class CaptureWorker:
    """Thread dedicada para contagem regressiva cancelavel e captura de quadros em disco."""

    def __init__(
        self,
        *,
        screen_capturer: ScreenCapturer,
        session_manager: SessionManager,
        region: Region,
        fps: int,
        countdown_seconds: int,
        countdown_step_seconds: float,
        stop_event: threading.Event,
        cancel_event: threading.Event,
        clock: Callable[[], float],
        on_countdown_tick: Callable[[int], None] | None = None,
        on_recording_started: Callable[[RecordingSession], None] | None = None,
        on_elapsed_changed: Callable[[int], None] | None = None,
        on_completed: Callable[[RecordingSession | None, LiteGifError | None, bool], None]
        | None = None,
    ) -> None:
        self._screen_capturer = screen_capturer
        self._session_manager = session_manager
        self._region = region
        self._fps = max(1, fps)
        self._countdown_seconds = max(0, countdown_seconds)
        self._countdown_step_seconds = max(0.0, countdown_step_seconds)
        self._stop_event = stop_event
        self._cancel_event = cancel_event
        self._clock = clock
        self._on_countdown_tick = on_countdown_tick
        self._on_recording_started = on_recording_started
        self._on_elapsed_changed = on_elapsed_changed
        self._on_completed = on_completed

        self.session: RecordingSession | None = None
        self.error: LiteGifError | None = None
        self._thread = threading.Thread(
            target=self._run,
            name="litegif-capture-worker",
            daemon=True,
        )

    def start(self) -> None:
        self._thread.start()

    def join(self, timeout: float | None = None) -> None:
        if self._thread.is_alive() and threading.current_thread() is not self._thread:
            self._thread.join(timeout=timeout)

    def is_alive(self) -> bool:
        return self._thread.is_alive()

    def _run(self) -> None:
        session: RecordingSession | None = None
        error: LiteGifError | None = None
        cancelled = False

        try:
            for remaining in range(self._countdown_seconds, 0, -1):
                if self._cancel_event.is_set() or self._stop_event.is_set():
                    cancelled = True
                    return
                if self._on_countdown_tick is not None:
                    self._on_countdown_tick(remaining)
                if self._countdown_step_seconds > 0 and self._cancel_event.wait(
                    self._countdown_step_seconds
                ):
                    cancelled = True
                    return
                if self._stop_event.is_set():
                    cancelled = True
                    return

            if self._cancel_event.is_set() or self._stop_event.is_set():
                cancelled = True
                return

            session = self._session_manager.create_session(
                width=self._region.width,
                height=self._region.height,
            )
            self.session = session
            if self._on_recording_started is not None:
                self._on_recording_started(session)

            frame_interval = 1.0 / self._fps
            default_frame_ms = max(1, round(1000 / self._fps))
            start_time = self._clock()

            while not self._stop_event.is_set() and not self._cancel_event.is_set():
                tick_start = self._clock()
                elapsed_ms = max(0, round((tick_start - start_time) * 1000))
                frame_img = self._screen_capturer.grab(self._region)
                try:
                    self._session_manager.add_frame(
                        session,
                        frame_img,
                        timestamp_ms=elapsed_ms,
                        duration_ms=default_frame_ms,
                    )
                finally:
                    frame_img.close()

                if self._on_elapsed_changed is not None:
                    self._on_elapsed_changed(elapsed_ms)

                elapsed_tick = self._clock() - tick_start
                sleep_for = max(0.0, frame_interval - elapsed_tick)
                if self._stop_event.wait(sleep_for) or self._cancel_event.is_set():
                    break

            if self._cancel_event.is_set():
                cancelled = True
                return

            if session.frame_count == 0:
                error = LiteGifError("error.recording.empty")
                return

            self._session_manager.save_manifest(session)
        except LiteGifError as exc:
            error = exc
        except OSError as exc:
            logger.warning("Erro de IO durante gravacao: %s", exc)
            error = LiteGifError("error.recording.disk_failed", reason=str(exc))
        except Exception as exc:
            logger.warning("Erro inesperado durante gravacao: %s", exc, exc_info=True)
            error = LiteGifError("error.capture.failed", reason=str(exc))
        finally:
            if (cancelled or error is not None) and session is not None:
                self._session_manager.cleanup_session(session)
                self.session = None
                session = None
            self.error = error
            if self._on_completed is not None:
                self._on_completed(session, error, cancelled)


class RecordingController:
    """Orquestra o ciclo de vida da gravacao (contagem, captura, parada e cancelamento)."""

    def __init__(
        self,
        *,
        screen_capturer: ScreenCapturer,
        session_manager: SessionManager,
        fps: int = DEFAULT_CAPTURE_FPS,
        countdown_seconds: int = DEFAULT_COUNTDOWN_SECONDS,
        countdown_step_seconds: float = 1.0,
        clock: Callable[[], float] = time.monotonic,
        on_state_changed: Callable[[RecordingState], None] | None = None,
        on_countdown_tick: Callable[[int], None] | None = None,
        on_elapsed_changed: Callable[[int], None] | None = None,
        on_finished: Callable[[RecordingSession], None] | None = None,
        on_cancelled: Callable[[], None] | None = None,
        on_error: Callable[[LiteGifError], None] | None = None,
    ) -> None:
        self._screen_capturer = screen_capturer
        self._session_manager = session_manager
        self._fps = fps
        self._countdown_seconds = countdown_seconds
        self._countdown_step_seconds = countdown_step_seconds
        self._clock = clock

        self.on_state_changed = on_state_changed
        self.on_countdown_tick = on_countdown_tick
        self.on_elapsed_changed = on_elapsed_changed
        self.on_finished = on_finished
        self.on_cancelled = on_cancelled
        self.on_error = on_error

        self._lock = threading.Lock()
        self._state: RecordingState = RecordingState.IDLE
        self._stop_event = threading.Event()
        self._cancel_event = threading.Event()
        self._worker: CaptureWorker | None = None
        self._active_session: RecordingSession | None = None
        self._last_session: RecordingSession | None = None

    @property
    def state(self) -> RecordingState:
        with self._lock:
            return self._state

    @property
    def countdown_seconds(self) -> int:
        return self._countdown_seconds

    @property
    def active_session(self) -> RecordingSession | None:
        with self._lock:
            return self._active_session

    @property
    def last_session(self) -> RecordingSession | None:
        with self._lock:
            return self._last_session

    def _set_state(self, new_state: RecordingState) -> None:
        with self._lock:
            if self._state == new_state:
                return
            self._state = new_state
        if self.on_state_changed is not None:
            self.on_state_changed(new_state)

    def start(self, target: CaptureTarget) -> None:
        """Inicia contagem regressiva de 3s e captura local de quadros em disco."""
        validate_region(target.region)
        with self._lock:
            if self._state != RecordingState.IDLE:
                return
            self._stop_event = threading.Event()
            self._cancel_event = threading.Event()
            self._active_session = None
            initial_state = (
                RecordingState.COUNTDOWN
                if self._countdown_seconds > 0
                else RecordingState.RECORDING
            )
            self._state = initial_state
            worker = CaptureWorker(
                screen_capturer=self._screen_capturer,
                session_manager=self._session_manager,
                region=target.region,
                fps=self._fps,
                countdown_seconds=self._countdown_seconds,
                countdown_step_seconds=self._countdown_step_seconds,
                stop_event=self._stop_event,
                cancel_event=self._cancel_event,
                clock=self._clock,
                on_countdown_tick=self._handle_countdown_tick,
                on_recording_started=self._handle_recording_started,
                on_elapsed_changed=self._handle_elapsed_changed,
                on_completed=self._handle_worker_completed,
            )
            self._worker = worker

        if self.on_state_changed is not None:
            self.on_state_changed(initial_state)
        worker.start()

    def stop(self) -> RecordingSession | None:
        """Para a gravacao imediatamente e retorna a sessao gravada para edicao."""
        with self._lock:
            worker = self._worker
            state = self._state
            if worker is None or state == RecordingState.IDLE:
                return None
            if state == RecordingState.COUNTDOWN:
                self._cancel_event.set()
            self._stop_event.set()
            if state == RecordingState.RECORDING:
                self._state = RecordingState.STOPPING

        worker.join(timeout=5.0)
        return worker.session

    def cancel(self) -> None:
        """Cancela contagem regressiva ou gravacao em andamento apagando temporarios."""
        with self._lock:
            worker = self._worker
            if worker is None:
                return
            self._cancel_event.set()
            self._stop_event.set()

        worker.join(timeout=5.0)

    def discard_session(self, session: RecordingSession | None = None) -> None:
        """Apaga arquivos temporarios de uma sessao concluida."""
        target = session or self._last_session
        if target is None:
            return
        self._session_manager.cleanup_session(target)
        with self._lock:
            if self._last_session is target:
                self._last_session = None

    def shutdown(self) -> None:
        """Encerra qualquer gravacao ativa e apaga todas as sessoes temporarias."""
        self.cancel()
        self._session_manager.cleanup_all_active()
        with self._lock:
            self._active_session = None
            self._last_session = None

    def _handle_countdown_tick(self, seconds_left: int) -> None:
        if self.on_countdown_tick is not None:
            self.on_countdown_tick(seconds_left)

    def _handle_recording_started(self, session: RecordingSession) -> None:
        with self._lock:
            self._active_session = session
        self._set_state(RecordingState.RECORDING)

    def _handle_elapsed_changed(self, elapsed_ms: int) -> None:
        if self.on_elapsed_changed is not None:
            self.on_elapsed_changed(elapsed_ms)

    def _handle_worker_completed(
        self,
        session: RecordingSession | None,
        error: LiteGifError | None,
        cancelled: bool,
    ) -> None:
        with self._lock:
            self._worker = None
            self._active_session = None
            if session is not None:
                self._last_session = session

        try:
            if cancelled:
                if self.on_cancelled is not None:
                    self.on_cancelled()
            elif error is not None:
                if self.on_error is not None:
                    self.on_error(error)
            elif session is not None and self.on_finished is not None:
                self.on_finished(session)
        finally:
            self._set_state(RecordingState.IDLE)
