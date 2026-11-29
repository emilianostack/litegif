"""Testes de renderizacao de anotacoes em quadros via FrameRenderer (H-005 T2)."""

from __future__ import annotations

from PIL import Image, ImageChops

from litegif.core.annotations import AnnotationKind, AnnotationStore
from litegif.core.renderer import FrameRenderer


def _images_differ(img_a: Image.Image, img_b: Image.Image) -> bool:
    diff = ImageChops.difference(img_a.convert("RGB"), img_b.convert("RGB"))
    return diff.getbbox() is not None


def test_renderer_draws_rect_arrow_and_text_only_within_time_range() -> None:
    base = Image.new("RGB", (240, 160), color=(30, 30, 30))
    store = AnnotationStore()
    store.add(
        AnnotationKind.RECT,
        x=20,
        y=20,
        x2=100,
        y2=80,
        color="#ef4444",
        full_gif=False,
        start_ms=200,
        end_ms=600,
    )
    store.add(
        AnnotationKind.ARROW,
        x=30,
        y=120,
        x2=150,
        y2=120,
        color="#22c55e",
        full_gif=False,
        start_ms=200,
        end_ms=600,
    )
    store.add(
        AnnotationKind.TEXT,
        x=40,
        y=90,
        x2=180,
        y2=115,
        text="Step 1",
        color="#ffffff",
        full_gif=False,
        start_ms=200,
        end_ms=600,
    )

    renderer = FrameRenderer()

    # Fora do intervalo: imagem identica ao quadro base
    before = renderer.render_frame(base, store.items, timestamp_ms=100)
    after = renderer.render_frame(base, store.items, timestamp_ms=700)
    assert not _images_differ(base, before)
    assert not _images_differ(base, after)

    # Dentro do intervalo: anotacoes sao desenhadas nas cores esperadas
    inside = renderer.render_frame(base, store.items, timestamp_ms=400)
    assert _images_differ(base, inside)
    assert inside.getpixel((20, 20)) == (0xEF, 0x44, 0x44)
    assert inside.getpixel((150, 120)) == (0x22, 0xC5, 0x5E)

    # Imagem original nao foi mutada
    assert base.getpixel((20, 20)) == (30, 30, 30)


def test_renderer_full_gif_and_scaled_coordinates() -> None:
    base_half = Image.new("RGB", (120, 80), color=(0, 0, 0))
    store = AnnotationStore()
    store.add(
        AnnotationKind.RECT,
        x=40,
        y=40,
        x2=120,
        y2=100,
        color="#2563eb",
        full_gif=True,
    )

    renderer = FrameRenderer()
    rendered = renderer.render_frame(
        base_half,
        store.items,
        timestamp_ms=9999,
        source_size=(240, 160),
    )
    # (40, 40) em 240x160 corresponde a (20, 20) em 120x80
    assert rendered.getpixel((20, 20)) == (0x25, 0x63, 0xEB)
    assert rendered.getpixel((0, 0)) == (0, 0, 0)
