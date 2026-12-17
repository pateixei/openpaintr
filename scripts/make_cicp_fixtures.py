#!/usr/bin/env python3
"""Writes small PNG files that state their color space with a cICP chunk.

tests/fixtures/images/metadata/cicp-srgb.png    primaries 1, transfer 13: sRGB
tests/fixtures/images/metadata/cicp-p3.png      primaries 12, transfer 13: Display P3
tests/fixtures/images/metadata/cicp-pq.png      primaries 9, transfer 16: BT.2020 PQ (HDR)
tests/fixtures/images/metadata/cicp-hlg.png     primaries 9, transfer 18: BT.2020 HLG (HDR)

Each is an 8 x 8 picture of saturated colors with no profile; the chunk goes
before the pixel data, as the PNG specification asks. Needs Pillow.
"""
import io
import pathlib
import struct
import zlib

from PIL import Image

FOLDER = pathlib.Path(__file__).resolve().parent.parent / "tests/fixtures/images/metadata"


def picture():
    image = Image.new("RGB", (8, 8))
    for y in range(8):
        for x in range(8):
            image.putpixel((x, y), (40 + 25 * x, 40 + 25 * y, 220 - 20 * x))
    out = io.BytesIO()
    image.save(out, "PNG", optimize=False)
    return out.getvalue()


def chunk(kind, data):
    body = kind + data
    return struct.pack(">I", len(data)) + body + struct.pack(">I", zlib.crc32(body))


def with_cicp(png, primaries, transfer):
    signature, rest = png[:8], png[8:]
    length = struct.unpack(">I", rest[:4])[0]
    header_end = 12 + length
    cicp = chunk(b"cICP", bytes([primaries, transfer, 0, 1]))
    return signature + rest[:header_end] + cicp + rest[header_end:]


base = picture()
for name, primaries, transfer in [
    ("srgb", 1, 13),
    ("p3", 12, 13),
    ("pq", 9, 16),
    ("hlg", 9, 18),
]:
    (FOLDER / f"cicp-{name}.png").write_bytes(with_cicp(base, primaries, transfer))
print("wrote 4 files")
