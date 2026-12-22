#!/usr/bin/env python3
"""Draws packaging/windows/openpaintr.ico from the shapes of packaging/openpaintr.svg.

The icon is three rounded squares on a 128 x 128 canvas, drawn at eight times
the size and reduced for each size of the file. Needs Pillow.
"""
import pathlib

from PIL import Image, ImageDraw

OUT = pathlib.Path(__file__).resolve().parent.parent / "packaging/windows/openpaintr.ico"
SIZES = [16, 24, 32, 48, 64, 128, 256]
SCALE = 8


def draw(size):
    big = size * SCALE
    unit = big / 128
    image = Image.new("RGBA", (big, big), (0, 0, 0, 0))

    def square(x, y, side, radius, color):
        layer = Image.new("RGBA", (big, big), (0, 0, 0, 0))
        ImageDraw.Draw(layer).rounded_rectangle(
            [x * unit, y * unit, (x + side) * unit - 1, (y + side) * unit - 1],
            radius=radius * unit,
            fill=color,
        )
        return Image.alpha_composite(image, layer)

    image = square(0, 0, 128, 24, (0x1F, 0x29, 0x37, 255))
    image = square(22, 22, 60, 8, (0x38, 0xBD, 0xF8, 255))
    # The SVG's pink square has 0.9 opacity.
    image = square(46, 46, 60, 8, (0xF4, 0x72, 0xB6, round(255 * 0.9)))
    return image.resize((size, size), Image.LANCZOS)


images = [draw(size) for size in SIZES]
OUT.parent.mkdir(parents=True, exist_ok=True)
images[-1].save(OUT, format="ICO", sizes=[(size, size) for size in SIZES], append_images=images[:-1])
print("wrote", OUT)
