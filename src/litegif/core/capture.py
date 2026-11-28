"""Servico de selecao e validacao do alvo de captura (area, janela ou tela inteira)."""

from __future__ import annotations

from litegif.core.errors import LiteGifError
from litegif.core.models import (
    MIN_CAPTURE_DIMENSION,
    CaptureMode,
    CaptureTarget,
    Region,
)
from litegif.platform.contracts import (
    MonitorInfo,
    PermissionChecker,
    PermissionStatus,
    ScreenCapturer,
    WindowInfo,
    WindowProvider,
)
from litegif.platform.factory import PlatformAdapters, create_platform_adapters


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
