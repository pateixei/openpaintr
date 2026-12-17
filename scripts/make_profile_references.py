#!/usr/bin/env python3
"""Converts a grid of colors between the built-in color spaces with LittleCMS.

Writes tests/fixtures/profiles/littlecms.rgb, which the test
crates/openpaintr-core/tests/profile_references.rs compares the conversions of
OpenPaintR with. Needs Pillow built with LittleCMS. Run
`cargo test -p openpaintr-core --test profile_references -- --ignored` first, so
that the profiles in the fixture are the ones the program holds.

Same names and order as the test: srgb, adobe-rgb, display-p3, prophoto-rgb;
every ordered pair of different spaces, source first, relative colorimetric,
8 bits, no black point compensation. Each conversion is the 17 x 17 x 17 grid in
the order red, green, blue, as RGB bytes.
"""
import io
import pathlib

from PIL import Image, ImageCms

STEPS = 17
NAMES = ["srgb", "adobe-rgb", "display-p3", "prophoto-rgb"]
FOLDER = pathlib.Path(__file__).resolve().parent.parent / "tests/fixtures/profiles"


def level(step):
    # Rust rounds halves away from zero; so does this for positive numbers.
    return int(step * 255 / (STEPS - 1) + 0.5)


grid = bytes(
    channel
    for r in range(STEPS)
    for g in range(STEPS)
    for b in range(STEPS)
    for channel in (level(r), level(g), level(b))
)
image = Image.frombytes("RGB", (len(grid) // 3, 1), grid)
profiles = {
    name: ImageCms.getOpenProfile(io.BytesIO((FOLDER / f"{name}.icc").read_bytes()))
    for name in NAMES
}
out = bytearray()
for source in NAMES:
    for target in NAMES:
        if source == target:
            continue
        transform = ImageCms.buildTransform(
            profiles[source],
            profiles[target],
            "RGB",
            "RGB",
            renderingIntent=ImageCms.Intent.RELATIVE_COLORIMETRIC,
            flags=0,
        )
        out += ImageCms.applyTransform(image, transform).tobytes()
(FOLDER / "littlecms.rgb").write_bytes(out)
print(f"wrote {len(out)} bytes")
