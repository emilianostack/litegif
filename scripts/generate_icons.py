"""Gera icones deterministicos do LiteGif (PNG, ICO e ICNS) usando apenas Pillow."""

from __future__ import annotations

import argparse
from dataclasses import dataclass
from pathlib import Path

from PIL import Image, ImageDraw

ROOT = Path(__file__).resolve().parent.parent
DEFAULT_ASSETS_DIR = ROOT / "packaging" / "assets"
MASTER_SIZE = 1024
ICO_SIZES: tuple[tuple[int, int], ...] = (
    (16, 16),
    (24, 24),
    (32, 32),
    (48, 48),
    (64, 64),
    (128, 128),
    (256, 256),
)
ICNS_EXTRA_SIZES: tuple[int, ...] = (512, 256, 128, 64, 32, 16)


@dataclass(frozen=True, slots=True)
class GeneratedIcons:
    """Caminhos dos arquivos de icone gerados."""

    png_path: Path
    ico_path: Path
    icns_path: Path


def _build_gradient_background(size: int) -> Image.Image:
    """Constroi fundo com gradiente azul/ciano deterministico."""
    grad = Image.new("RGBA", (size, size))
    draw = ImageDraw.Draw(grad)
    top_rgb = (15, 23, 42)  # #0f172a
    mid_rgb = (29, 78, 216)  # #1d4ed8
    bot_rgb = (14, 165, 233)  # #0ea5e9
    denom = max(1, size - 1)
    for y in range(size):
        t = y / denom
        if t < 0.55:
            local = t / 0.55
            r = round(top_rgb[0] + (mid_rgb[0] - top_rgb[0]) * local)
            g = round(top_rgb[1] + (mid_rgb[1] - top_rgb[1]) * local)
            b = round(top_rgb[2] + (mid_rgb[2] - top_rgb[2]) * local)
        else:
            local = (t - 0.55) / 0.45
            r = round(mid_rgb[0] + (bot_rgb[0] - mid_rgb[0]) * local)
            g = round(mid_rgb[1] + (bot_rgb[1] - mid_rgb[1]) * local)
            b = round(mid_rgb[2] + (bot_rgb[2] - mid_rgb[2]) * local)
        draw.line([(0, y), (size - 1, y)], fill=(r, g, b, 255))
    return grad


def render_master_icon(size: int = MASTER_SIZE) -> Image.Image:
    """Renderiza o icone mestre do LiteGif em RGBA com cantoneiras de captura e botao REC."""
    if size < 16:
        raise ValueError("size deve ser >= 16")

    canvas = Image.new("RGBA", (size, size), (0, 0, 0, 0))
    margin = round(size * 0.06)
    radius = round(size * 0.22)

    # Mascara arredondada para o fundo gradiente
    mask = Image.new("L", (size, size), 0)
    mask_draw = ImageDraw.Draw(mask)
    mask_draw.rounded_rectangle(
        [margin, margin, size - margin - 1, size - margin - 1],
        radius=radius,
        fill=255,
    )
    gradient = _build_gradient_background(size)
    canvas.paste(gradient, (0, 0), mask)
    gradient.close()
    mask.close()

    draw = ImageDraw.Draw(canvas)

    # Borda sutil externa
    border_w = max(2, round(size * 0.018))
    draw.rounded_rectangle(
        [margin, margin, size - margin - 1, size - margin - 1],
        radius=radius,
        outline=(226, 232, 240, 120),
        width=border_w,
    )

    # Cantoneiras de captura de area (4 cantos internos brancos)
    pad = round(size * 0.22)
    arm = round(size * 0.16)
    stroke = max(3, round(size * 0.055))
    white = (248, 250, 252, 255)
    left, top = pad, pad
    right, bottom = size - pad - 1, size - pad - 1

    # Superior esquerdo
    draw.line([(left, top + arm), (left, top), (left + arm, top)], fill=white, width=stroke)
    # Superior direito
    draw.line([(right - arm, top), (right, top), (right, top + arm)], fill=white, width=stroke)
    # Inferior esquerdo
    draw.line(
        [(left, bottom - arm), (left, bottom), (left + arm, bottom)], fill=white, width=stroke
    )
    # Inferior direito
    draw.line(
        [(right - arm, bottom), (right, bottom), (right, bottom - arm)],
        fill=white,
        width=stroke,
    )

    # Anel branco + ponto central vermelho de gravacao (REC)
    cx = size // 2
    cy = size // 2
    outer_r = round(size * 0.19)
    inner_r = round(size * 0.135)
    ring_w = max(2, round(size * 0.028))

    draw.ellipse(
        [cx - outer_r, cy - outer_r, cx + outer_r, cy + outer_r],
        outline=white,
        width=ring_w,
    )
    draw.ellipse(
        [cx - inner_r, cy - inner_r, cx + inner_r, cy + inner_r],
        fill=(239, 68, 68, 255),
    )

    # Pequeno reflexo suave para profundidade
    hl_r = max(2, round(size * 0.032))
    hl_dx = round(size * 0.042)
    hl_dy = round(size * 0.042)
    draw.ellipse(
        [cx - hl_dx - hl_r, cy - hl_dy - hl_r, cx - hl_dx + hl_r, cy - hl_dy + hl_r],
        fill=(254, 202, 202, 180),
    )

    return canvas


def generate_icons(output_dir: Path = DEFAULT_ASSETS_DIR) -> GeneratedIcons:
    """Gera litegif.png (1024x1024), litegif.ico (16..256) e litegif.icns na pasta informada."""
    out_dir = Path(output_dir)
    out_dir.mkdir(parents=True, exist_ok=True)

    png_path = out_dir / "litegif.png"
    ico_path = out_dir / "litegif.ico"
    icns_path = out_dir / "litegif.icns"

    master = render_master_icon(MASTER_SIZE)
    try:
        master.save(png_path, format="PNG", optimize=True)

        ico_frames = [
            master.resize(sz, Image.Resampling.LANCZOS) for sz in ICO_SIZES
        ]
        try:
            ico_frames[-1].save(
                ico_path,
                format="ICO",
                sizes=list(ICO_SIZES),
                append_images=ico_frames[:-1],
            )
        finally:
            for frame in ico_frames:
                frame.close()

        icns_extras = [
            master.resize((sz, sz), Image.Resampling.LANCZOS) for sz in ICNS_EXTRA_SIZES
        ]
        try:
            master.save(icns_path, format="ICNS", append_images=icns_extras)
        finally:
            for extra in icns_extras:
                extra.close()
    finally:
        master.close()

    return GeneratedIcons(png_path=png_path, ico_path=ico_path, icns_path=icns_path)


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(
        description="Gera os icones PNG, ICO e ICNS do LiteGif de forma deterministica."
    )
    parser.add_argument(
        "--output-dir",
        type=Path,
        default=DEFAULT_ASSETS_DIR,
        help="Diretorio de destino dos icones (padrao: packaging/assets).",
    )
    args = parser.parse_args(argv)
    generated = generate_icons(args.output_dir)
    print(f"OK icones gerados em {generated.png_path.parent}:")
    print(f"  - {generated.png_path.name} ({generated.png_path.stat().st_size} bytes)")
    print(f"  - {generated.ico_path.name} ({generated.ico_path.stat().st_size} bytes)")
    print(f"  - {generated.icns_path.name} ({generated.icns_path.stat().st_size} bytes)")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
