"""Renderizador de anotacoes (texto, seta e retangulo) sobre quadros com Pillow."""

from __future__ import annotations

import math
from collections.abc import Sequence

from PIL import Image, ImageDraw, ImageFont

from litegif.core.annotations import Annotation, AnnotationKind

_FONT_CANDIDATES: tuple[str, ...] = (
    "DejaVuSans-Bold.ttf",
    "DejaVuSans.ttf",
    "arial.ttf",
    "Helvetica.ttc",
)


def _load_font(size: int) -> ImageFont.ImageFont | ImageFont.FreeTypeFont:
    clamped = max(8, int(size))
    for name in _FONT_CANDIDATES:
        try:
            return ImageFont.truetype(name, size=clamped)
        except OSError:
            continue
    try:
        return ImageFont.load_default(size=clamped)
    except TypeError:
        return ImageFont.load_default()


def _arrow_head_polygon(
    x1: float,
    y1: float,
    x2: float,
    y2: float,
    head_length: float,
    head_half_width: float,
) -> list[tuple[float, float]]:
    angle = math.atan2(y2 - y1, x2 - x1)
    back_x = x2 - head_length * math.cos(angle)
    back_y = y2 - head_length * math.sin(angle)
    perp_x = -math.sin(angle) * head_half_width
    perp_y = math.cos(angle) * head_half_width
    return [
        (x2, y2),
        (back_x + perp_x, back_y + perp_y),
        (back_x - perp_x, back_y - perp_y),
    ]


class FrameRenderer:
    """Desenha anotacoes ativas em um quadro Pillow mantendo fidelidade com o canvas."""

    def render_frame(
        self,
        image: Image.Image,
        annotations: Sequence[Annotation],
        timestamp_ms: int,
        *,
        source_size: tuple[int, int] | None = None,
    ) -> Image.Image:
        """Retorna nova imagem RGB com as anotacoes visiveis no timestamp_ms."""
        active = [ann for ann in annotations if ann.is_visible_at(timestamp_ms)]
        output = image.convert("RGB") if image.mode != "RGB" else image.copy()
        if not active:
            return output

        if source_size is not None and source_size[0] > 0 and source_size[1] > 0:
            scale_x = output.width / source_size[0]
            scale_y = output.height / source_size[1]
        else:
            scale_x = 1.0
            scale_y = 1.0
        avg_scale = (scale_x + scale_y) / 2.0

        draw = ImageDraw.Draw(output)
        for ann in active:
            self._draw_annotation(draw, ann, scale_x=scale_x, scale_y=scale_y, avg_scale=avg_scale)
        return output

    def _draw_annotation(
        self,
        draw: ImageDraw.ImageDraw,
        ann: Annotation,
        *,
        scale_x: float,
        scale_y: float,
        avg_scale: float,
    ) -> None:
        x1 = round(ann.x * scale_x)
        y1 = round(ann.y * scale_y)
        x2 = round(ann.x2 * scale_x)
        y2 = round(ann.y2 * scale_y)
        stroke = max(1, round(ann.stroke_width * avg_scale))

        if ann.kind == AnnotationKind.RECT:
            left, right = min(x1, x2), max(x1, x2)
            top, bottom = min(y1, y2), max(y1, y2)
            draw.rectangle([left, top, right, bottom], outline=ann.color, width=stroke)
            return

        if ann.kind == AnnotationKind.ARROW:
            draw.line([(x1, y1), (x2, y2)], fill=ann.color, width=stroke)
            length = math.hypot(x2 - x1, y2 - y1)
            head_len = min(max(10.0, stroke * 4.0), max(6.0, length * 0.45))
            head_half = max(5.0, head_len * 0.5)
            poly = _arrow_head_polygon(x1, y1, x2, y2, head_len, head_half)
            draw.polygon(poly, fill=ann.color)
            return

        if ann.kind == AnnotationKind.TEXT and ann.text.strip():
            font = _load_font(max(8, round(ann.font_size * avg_scale)))
            stroke_outline = "#000000" if ann.color.lower() != "#111827" else "#ffffff"
            draw.text(
                (x1, y1),
                ann.text,
                fill=ann.color,
                font=font,
                stroke_width=max(1, round(avg_scale)),
                stroke_fill=stroke_outline,
            )
