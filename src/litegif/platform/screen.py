"""Adaptador de captura de tela e monitores com mss e suporte a escala DPI."""

from __future__ import annotations

import logging
import sys
from collections.abc import Callable
from typing import Any

import mss
from PIL import Image

from litegif.core.errors import LiteGifError
from litegif.core.models import MIN_CAPTURE_DIMENSION, Region
from litegif.platform.contracts import MonitorInfo

logger = logging.getLogger(__name__)


def enable_dpi_awareness() -> bool:
    """Ativa DPI awareness por monitor no Windows para evitar deslocamento de coordenadas."""
    if sys.platform != "win32":
        return False
    try:
        import ctypes

        # DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2 = -4
        user32 = ctypes.windll.user32
        if hasattr(user32, "SetProcessDpiAwarenessContext"):
            if user32.SetProcessDpiAwarenessContext(ctypes.c_void_p(-4)):
                return True
        shcore = getattr(ctypes.windll, "shcore", None)
        if shcore is not None and hasattr(shcore, "SetProcessDpiAwareness"):
            # PROCESS_PER_MONITOR_DPI_AWARE = 2
            result = shcore.SetProcessDpiAwareness(2)
            if result == 0:
                return True
        if hasattr(user32, "SetProcessDPIAware"):
            return bool(user32.SetProcessDPIAware())
    except Exception:
        logger.debug("Nao foi possivel ativar DPI awareness no Windows", exc_info=True)
    return False


def scale_region(region: Region, scale_factor: float) -> Region:
    """Aplica fator de escala DPI a uma regiao retangular."""
    if scale_factor <= 0:
        raise ValueError("scale_factor deve ser maior que zero")
    if scale_factor == 1.0:
        return region
    return Region(
        left=round(region.left * scale_factor),
        top=round(region.top * scale_factor),
        width=round(region.width * scale_factor),
        height=round(region.height * scale_factor),
    )


class MssScreenCapturer:
    """Implementa ScreenCapturer usando mss (multi-monitor, Windows e macOS)."""

    def __init__(
        self,
        *,
        mss_factory: Callable[[], Any] | None = None,
        dpi_scale: float = 1.0,
    ) -> None:
        if dpi_scale <= 0:
            raise ValueError("dpi_scale deve ser maior que zero")
        self._mss_factory = mss_factory or mss.mss
        self._dpi_scale = dpi_scale

    @property
    def dpi_scale(self) -> float:
        return self._dpi_scale

    def list_monitors(self) -> list[MonitorInfo]:
        """Lista os monitores fisicos disponiveis no sistema."""
        try:
            with self._mss_factory() as sct:
                raw_monitors = list(sct.monitors)
        except Exception as exc:
            logger.warning("Falha ao listar monitores via mss: %s", exc)
            return []

        if not raw_monitors:
            return []

        # No mss, o indice 0 representa o desktop virtual combinado e 1..N os monitores fisicos.
        physical = raw_monitors[1:] if len(raw_monitors) > 1 else raw_monitors
        has_origin = any(
            int(m.get("left", 0)) == 0 and int(m.get("top", 0)) == 0 for m in physical
        )

        monitors: list[MonitorInfo] = []
        for idx, mon in enumerate(physical, start=1):
            region = Region(
                left=int(mon["left"]),
                top=int(mon["top"]),
                width=int(mon["width"]),
                height=int(mon["height"]),
            )
            if not region.is_valid():
                continue
            is_primary = (
                (region.left == 0 and region.top == 0) if has_origin else (idx == 1)
            )
            monitors.append(
                MonitorInfo(
                    id=idx,
                    name=f"Monitor {idx}",
                    region=region,
                    is_primary=is_primary,
                )
            )
        return monitors

    def virtual_desktop_region(self) -> Region:
        """Retorna a regiao combinada de todos os monitores (indice 0 do mss)."""
        try:
            with self._mss_factory() as sct:
                raw_monitors = list(sct.monitors)
        except Exception as exc:
            raise LiteGifError("error.capture.failed", reason=str(exc)) from exc

        if not raw_monitors:
            raise LiteGifError("error.capture.failed", reason="no monitors available")
        virt = raw_monitors[0]
        return Region(
            left=int(virt["left"]),
            top=int(virt["top"]),
            width=int(virt["width"]),
            height=int(virt["height"]),
        )

    def grab(self, region: Region) -> Image.Image:
        """Captura uma imagem RGB da regiao solicitada."""
        if not region.is_valid():
            raise LiteGifError("error.area.too_small", min_px=MIN_CAPTURE_DIMENSION)

        scaled = scale_region(region, self._dpi_scale)
        if not scaled.is_valid():
            raise LiteGifError("error.area.too_small", min_px=MIN_CAPTURE_DIMENSION)

        bbox = {
            "left": scaled.left,
            "top": scaled.top,
            "width": scaled.width,
            "height": scaled.height,
        }
        try:
            with self._mss_factory() as sct:
                shot = sct.grab(bbox)
        except Exception as exc:
            logger.warning("Falha na captura de tela via mss: %s", exc)
            raise LiteGifError("error.capture.failed", reason=str(exc)) from exc

        return Image.frombytes("RGB", shot.size, shot.bgra, "raw", "BGRX")
