"""Draw app.ico: the amber tile with a play mark that the title bar shows
(ui::logo). Run with Pillow installed:

    python assets/make-icon.py
"""

from pathlib import Path

from PIL import Image, ImageDraw

AMBER = (0xFF, 0xB0, 0x20, 0xFF)
DARK = (0x1A, 0x1A, 0x1A, 0xFF)
SIZES = [16, 20, 24, 32, 40, 48, 64, 128, 256]
SUPERSAMPLE = 8


def draw(size: int) -> Image.Image:
    big = size * SUPERSAMPLE
    unit = big / 32
    img = Image.new("RGBA", (big, big), (0, 0, 0, 0))
    d = ImageDraw.Draw(img)
    d.rounded_rectangle([0, 0, big - 1, big - 1], radius=7 * unit, fill=AMBER)
    d.polygon([(11 * unit, 8 * unit), (25 * unit, 16 * unit), (11 * unit, 24 * unit)], fill=DARK)
    return img.resize((size, size), Image.LANCZOS)


def main() -> None:
    out = Path(__file__).with_name("app.ico")
    images = [draw(s) for s in SIZES]
    images[-1].save(out, format="ICO", sizes=[(s, s) for s in SIZES], append_images=images[:-1])
    print(f"wrote {out}")


if __name__ == "__main__":
    main()
