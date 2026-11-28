"""Overlay transparente para selecao de area recortada por arraste de retangulo."""

from __future__ import annotations

import tkinter as tk
from collections.abc import Callable

from litegif.core.i18n import I18nService
from litegif.core.models import Region


def normalize_drag_rectangle(
    start_x: int,
    start_y: int,
    end_x: int,
    end_y: int,
    *,
    offset_x: int = 0,
    offset_y: int = 0,
    scale_factor: float = 1.0,
) -> Region:
    """Normaliza coordenadas de arraste em qualquer direcao para uma Region em pixels."""
    if scale_factor <= 0:
        raise ValueError("scale_factor deve ser maior que zero")
    x1 = min(start_x, end_x) + offset_x
    y1 = min(start_y, end_y) + offset_y
    x2 = max(start_x, end_x) + offset_x
    y2 = max(start_y, end_y) + offset_y
    return Region(
        left=round(x1 * scale_factor),
        top=round(y1 * scale_factor),
        width=round((x2 - x1) * scale_factor),
        height=round((y2 - y1) * scale_factor),
    )


def format_dimensions(region: Region) -> str:
    """Formata dimensoes da regiao selecionada em pixels."""
    return f"{region.width} x {region.height} px"


def format_tk_geometry(bounds: Region) -> str:
    """Formata string de geometria Tk preservando coordenadas negativas absolutas."""
    return f"{bounds.width}x{bounds.height}+{bounds.left}+{bounds.top}"


class AreaSelectionOverlay:
    """Janela overlay sobre a tela para arrastar o retangulo de captura."""

    def __init__(
        self,
        parent: tk.Misc,
        *,
        bounds: Region,
        i18n: I18nService,
        on_selected: Callable[[Region], None],
        on_cancelled: Callable[[], None] | None = None,
        scale_factor: float = 1.0,
    ) -> None:
        self._bounds = bounds
        self._i18n = i18n
        self._on_selected = on_selected
        self._on_cancelled = on_cancelled
        self._scale_factor = scale_factor

        self._start_x: int | None = None
        self._start_y: int | None = None
        self._rect_id: int | None = None
        self._dim_text_id: int | None = None
        self._closed = False

        self.window = tk.Toplevel(parent)
        self.window.overrideredirect(True)
        self.window.attributes("-topmost", True)
        try:
            self.window.attributes("-alpha", 0.30)
        except tk.TclError:
            pass
        self.window.geometry(format_tk_geometry(bounds))

        self.canvas = tk.Canvas(
            self.window,
            cursor="crosshair",
            bg="#111827",
            highlightthickness=0,
        )
        self.canvas.pack(fill="both", expand=True)

        self._hint_id = self.canvas.create_text(
            max(20, bounds.width // 2),
            28,
            text=self._i18n.t("capture.overlay.hint"),
            fill="#ffffff",
            font=("TkDefaultFont", 12, "bold"),
        )

        self.canvas.bind("<ButtonPress-1>", self._handle_press)
        self.canvas.bind("<B1-Motion>", self._handle_motion)
        self.canvas.bind("<ButtonRelease-1>", self._handle_release)
        self.canvas.bind("<ButtonPress-3>", self._handle_cancel)
        self.canvas.bind("<Escape>", self._handle_cancel)
        self.window.bind("<Escape>", self._handle_cancel)
        self.window.focus_force()
        self.canvas.focus_set()

    def _handle_press(self, event: tk.Event[tk.Misc]) -> None:
        self.start_drag(int(event.x), int(event.y))

    def _handle_motion(self, event: tk.Event[tk.Misc]) -> None:
        self.update_drag(int(event.x), int(event.y))

    def _handle_release(self, event: tk.Event[tk.Misc]) -> None:
        self.finish_drag(int(event.x), int(event.y))

    def _handle_cancel(self, _event: tk.Event[tk.Misc]) -> None:
        self.cancel()

    def start_drag(self, x: int, y: int) -> None:
        self._start_x = x
        self._start_y = y
        if self._rect_id is not None:
            self.canvas.delete(self._rect_id)
        if self._dim_text_id is not None:
            self.canvas.delete(self._dim_text_id)
        self._rect_id = self.canvas.create_rectangle(
            x,
            y,
            x,
            y,
            outline="#22c55e",
            width=2,
            fill="#38bdf8",
            stipple="gray25",
        )
        self._dim_text_id = self.canvas.create_text(
            x + 8,
            max(16, y - 12),
            text="0 x 0 px",
            anchor="w",
            fill="#ffffff",
            font=("TkDefaultFont", 10, "bold"),
        )

    def update_drag(self, x: int, y: int) -> Region | None:
        if self._start_x is None or self._start_y is None or self._rect_id is None:
            return None
        region = normalize_drag_rectangle(
            self._start_x,
            self._start_y,
            x,
            y,
            offset_x=self._bounds.left,
            offset_y=self._bounds.top,
            scale_factor=self._scale_factor,
        )
        outline = "#22c55e" if region.is_valid() else "#ef4444"
        self.canvas.coords(self._rect_id, self._start_x, self._start_y, x, y)
        self.canvas.itemconfigure(self._rect_id, outline=outline)
        if self._dim_text_id is not None:
            left = min(self._start_x, x)
            top = min(self._start_y, y)
            self.canvas.coords(self._dim_text_id, left + 6, max(16, top - 12))
            self.canvas.itemconfigure(self._dim_text_id, text=format_dimensions(region))
        return region

    def finish_drag(self, x: int, y: int) -> Region | None:
        if self._start_x is None or self._start_y is None:
            return None
        region = normalize_drag_rectangle(
            self._start_x,
            self._start_y,
            x,
            y,
            offset_x=self._bounds.left,
            offset_y=self._bounds.top,
            scale_factor=self._scale_factor,
        )
        self.close()
        self._on_selected(region)
        return region

    def cancel(self) -> None:
        if self._closed:
            return
        self.close()
        if self._on_cancelled is not None:
            self._on_cancelled()

    def close(self) -> None:
        if self._closed:
            return
        self._closed = True
        if self.window.winfo_exists():
            self.window.destroy()
