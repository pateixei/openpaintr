"""Writes the reference images of the codec tests with Pillow, an implementation
independent of OpenPaintR's codecs, with the pixels that each should open as.

    python3 -I scripts/make_image_fixtures.py [format ...]

Each image NAME comes with NAME.rgba: the width and height as two little-endian
32-bit integers, then the pixels as RGBA bytes, row by row. Run it again only to
add images: another version of Pillow may write the files differently.

Files named paintnet-* were saved by Paint.NET 5.2 with its default options, and
their .rgba pixels come from Paint.NET's own PNG export of them; they are copied
in, not written by this script.
"""

import io
import struct
import sys
import zlib
from pathlib import Path

from PIL import Image, ImageCms, TiffImagePlugin

ROOT = Path(__file__).resolve().parent.parent / "tests" / "fixtures" / "images"
WIDTH, HEIGHT = 23, 17


def source():
    """Gradients with partial transparency on the right half."""
    image = Image.new("RGBA", (WIDTH, HEIGHT))
    pixels = image.load()
    for y in range(HEIGHT):
        for x in range(WIDTH):
            alpha = 255 if x < WIDTH // 2 else (x * 9 + y * 5) % 256
            pixels[x, y] = (x * 255 // WIDTH, y * 255 // HEIGHT, (x * 31 + y * 7) % 256, alpha)
    return image


def save(folder, name, image, expected=None, **options):
    directory = ROOT / folder
    directory.mkdir(parents=True, exist_ok=True)
    path = directory / name
    image.save(path, **options)
    if expected is None:
        with Image.open(path) as written:
            expected = written.convert("RGBA")
    data = struct.pack("<II", *expected.size) + expected.tobytes()
    (directory / (name + ".rgba")).write_bytes(data)


def png():
    rgba = source()
    rgb = rgba.convert("RGB")
    save("png", "rgba.png", rgba)
    save("png", "rgb.png", rgb)
    save("png", "gray.png", rgb.convert("L"))
    save("png", "gray-alpha.png", rgba.convert("LA"))
    save("png", "palette.png", rgb.quantize(32))
    save("png", "black-and-white.png", rgb.convert("1"))
    # Sixteen bits are reduced to their high byte.
    values = [(x * 2749 + y * 977) % 65536 for y in range(HEIGHT) for x in range(WIDTH)]
    deep = Image.new("I;16", (WIDTH, HEIGHT))
    deep.putdata(values)
    high = Image.new("L", (WIDTH, HEIGHT))
    high.putdata([value >> 8 for value in values])
    save("png", "gray16.png", deep, expected=high.convert("RGBA"))


def jpeg():
    rgb = source().convert("RGB")
    save("jpg", "rgb.jpg", rgb, quality=92)
    save("jpg", "subsampled.jpg", rgb, quality=75, subsampling=2)
    save("jpg", "progressive.jpg", rgb, quality=85, progressive=True)
    save("jpg", "gray.jpg", rgb.convert("L"), quality=92)
    save("jpg", "cmyk.jpg", rgb.convert("CMYK"), quality=92)
    # A photograph stored on its side: it opens upright.
    exif = Image.Exif()
    exif[0x0112] = 6
    plain = ROOT / "jpg" / "rgb.jpg"
    with Image.open(plain) as written:
        upright = written.convert("RGBA").transpose(Image.Transpose.ROTATE_270)
    save("jpg", "sideways.jpg", rgb, expected=upright, quality=92, exif=exif.tobytes())


def bmp():
    rgba = source()
    rgb = rgba.convert("RGB")
    save("bmp", "rgb.bmp", rgb)
    save("bmp", "rgba.bmp", rgba)
    save("bmp", "gray.bmp", rgb.convert("L"))
    save("bmp", "palette.bmp", rgb.quantize(32))
    save("bmp", "black-and-white.bmp", rgb.convert("1"))
    # A bitmap without its file header, as .dib files may be.
    directory = ROOT / "bmp"
    plain = (directory / "rgb.bmp").read_bytes()
    (directory / "headerless.dib").write_bytes(plain[14:])
    (directory / "headerless.dib.rgba").write_bytes((directory / "rgb.bmp.rgba").read_bytes())
    # Run-length encoded, which Pillow does not write: each row is runs of a
    # palette index.
    palette = [(0, 0, 0), (220, 40, 30), (30, 200, 60), (40, 60, 210)]
    rows = [[(x // 5 + y // 3) % 4 for x in range(WIDTH)] for y in range(HEIGHT)]
    data = bytearray()
    for row in reversed(rows):
        x = 0
        while x < WIDTH:
            run = 1
            while x + run < WIDTH and row[x + run] == row[x]:
                run += 1
            data += bytes((run, row[x]))
            x += run
        data += b"\x00\x00"
    data += b"\x00\x01"
    colors = b"".join(bytes((blue, green, red, 0)) for red, green, blue in palette)
    offset = 14 + 40 + len(colors)
    header = struct.pack("<2sIHHI", b"BM", offset + len(data), 0, 0, offset)
    info = struct.pack("<IiiHHIIiiII", 40, WIDTH, HEIGHT, 1, 8, 1, len(data), 0, 0, 4, 0)
    (directory / "runs.rle").write_bytes(header + info + colors + bytes(data))
    pixels = bytes(value for row in rows for index in row for value in (*palette[index], 255))
    (directory / "runs.rle.rgba").write_bytes(struct.pack("<II", WIDTH, HEIGHT) + pixels)


def tga():
    rgba = source()
    rgb = rgba.convert("RGB")
    images = {"rgb": rgb, "rgba": rgba, "gray": rgb.convert("L"), "palette": rgb.quantize(32)}
    for name, image in images.items():
        save("tga", f"{name}.tga", image)
        save("tga", f"{name}-rle.tga", image, compression="tga_rle")


def tif():
    rgba = source()
    rgb = rgba.convert("RGB")
    for name, compression in (
        ("raw", "raw"),
        ("lzw", "tiff_lzw"),
        ("deflate", "tiff_adobe_deflate"),
        ("packbits", "packbits"),
        ("jpeg", "jpeg"),
    ):
        save("tif", f"rgb-{name}.tif", rgb, compression=compression)
    save("tif", "rgba.tif", rgba, compression="tiff_lzw")
    save("tif", "gray.tif", rgb.convert("L"))
    save("tif", "palette.tif", rgb.quantize(32))
    save("tif", "cmyk.tif", rgb.convert("CMYK"))
    black = rgb.convert("1")
    save("tif", "fax-group3.tif", black, compression="group3")
    save("tif", "fax-group4.tif", black, compression="group4")
    # Sixteen bits are reduced to their high byte.
    values = [(x * 2749 + y * 977) % 65536 for y in range(HEIGHT) for x in range(WIDTH)]
    deep = Image.new("I;16", (WIDTH, HEIGHT))
    deep.putdata(values)
    high = Image.new("L", (WIDTH, HEIGHT))
    high.putdata([value >> 8 for value in values])
    save("tif", "gray16.tif", deep, expected=high.convert("RGBA"))
    # Of several pages, the first opens.
    pages = [rgb.rotate(180), rgb.convert("L").convert("RGB")]
    save("tif", "pages.tif", rgb, expected=rgb.convert("RGBA"), save_all=True, append_images=pages)
    upright = rgb.convert("RGBA").transpose(Image.Transpose.ROTATE_270)
    save("tif", "sideways.tif", rgb, expected=upright, tiffinfo={274: 6})
    # Floating point samples are refused: no reference pixels.
    (ROOT / "refused").mkdir(parents=True, exist_ok=True)
    rgb.convert("F").save(ROOT / "refused" / "float.tif")


def gif():
    rgb = source().convert("RGB")
    palette = rgb.quantize(32)
    save("gif", "static.gif", palette)
    save("gif", "interlaced.gif", palette, interlace=True)
    save("gif", "transparent.gif", palette, transparency=3)
    # Of an animation, the first frame opens.
    frames = [palette.rotate(angle) for angle in (0, 90, 180)]
    save("gif", "animated.gif", frames[0], save_all=True, append_images=frames[1:], duration=100, loop=0)


def webp():
    rgba = source()
    save("webp", "lossless.webp", rgba, lossless=True)
    save("webp", "lossy.webp", rgba.convert("RGB"), quality=90)
    save("webp", "lossy-alpha.webp", rgba, quality=90)
    # Of an animation, the first frame opens.
    frames = [rgba, rgba.rotate(180), rgba.rotate(90)]
    save("webp", "animated.webp", rgba, save_all=True, append_images=frames[1:], duration=100, loop=0, lossless=True)


def dds():
    rgba = source()
    save("dds", "rgba.dds", rgba)
    save("dds", "rgb.dds", rgba.convert("RGB"))
    save("dds", "dxt1.dds", rgba, pixel_format="DXT1")
    save("dds", "dxt3.dds", rgba, pixel_format="DXT3")
    save("dds", "dxt5.dds", rgba, pixel_format="DXT5")
    # Pillow's DX10 headers ("BC3", "BC5") have an array size of 0 and a
    # typeless format, which DirectXTex refuses too, so they are not references.


def apng():
    rgba = source()
    frames = [rgba, rgba.rotate(180), rgba.rotate(90)]
    save("png", "animated.png", rgba, expected=rgba, save_all=True, append_images=frames[1:], duration=100, loop=0)


def exif_block(thumbnail):
    """A big-endian EXIF block, as cameras write: IFD0 stored sideways, the Exif
    and GPS directories, a maker note, and IFD1 with a thumbnail."""

    def directory(entries, start, following=0):
        head = 2 + 12 * len(entries) + 4
        table, extra = b"", b""
        for tag, kind, count, data in entries:
            if len(data) <= 4:
                value = data.ljust(4, b"\0")
            else:
                value = struct.pack(">I", start + head + len(extra))
                extra += data + b"\0" * (len(data) & 1)
            table += struct.pack(">HHI", tag, kind, count) + value
        return struct.pack(">H", len(entries)) + table + struct.pack(">I", following) + extra

    def short(value):
        return struct.pack(">H", value)

    def long(value):
        return struct.pack(">I", value)

    def rationals(*values):
        return b"".join(struct.pack(">II", a, b) for a, b in values)

    def main(exif_at, gps_at):
        return [(271, 2, 5, b"ACME\0"), (274, 3, 1, short(6)), (282, 5, 1, rationals((72, 1))),
                (283, 5, 1, rationals((72, 1))), (296, 3, 1, short(2)),
                (315, 2, 7, b"Artist\0"), (34665, 4, 1, long(exif_at)), (34853, 4, 1, long(gps_at))]

    exif = [(36867, 2, 20, b"2026:11:29 10:00:00\0"), (37500, 7, len(MAKER), MAKER),
            (40962, 4, 1, long(WIDTH * 8)), (40963, 4, 1, long(HEIGHT * 8))]
    gps = [(1, 2, 2, b"S\0"), (2, 5, 3, rationals((12, 1), (34, 1), (56, 1)))]

    def preview(at):
        return [(259, 3, 1, short(6)), (513, 4, 1, long(at)), (514, 4, 1, long(len(thumbnail)))]

    exif_at = 8 + len(directory(main(0, 0), 8))
    gps_at = exif_at + len(directory(exif, exif_at))
    next_at = gps_at + len(directory(gps, gps_at))
    thumbnail_at = next_at + len(directory(preview(0), next_at))
    return (b"MM\0*" + long(8) + directory(main(exif_at, gps_at), 8, next_at)
            + directory(exif, exif_at) + directory(gps, gps_at)
            + directory(preview(thumbnail_at), next_at) + thumbnail)


MAKER = b"ACME maker note " + bytes(range(48))
XMP = (b'<x:xmpmeta xmlns:x="adobe:ns:meta/"><rdf:Description '
       b'tiff:Orientation="6"/></x:xmpmeta>')
IPTC = b"\x1c\x02\x78\x00\x05hello"
VIDEO = b"\0\0\0\x18ftypmp42 data that follows the picture"


def metadata():
    """Files holding every kind of metadata that is carried over."""
    directory = ROOT / "metadata"
    directory.mkdir(parents=True, exist_ok=True)
    large = source().convert("RGB").resize((WIDTH * 8, HEIGHT * 8))
    profile = ImageCms.ImageCmsProfile(ImageCms.createProfile("sRGB")).tobytes()
    small = io.BytesIO()
    thumbnail = large.copy()
    thumbnail.thumbnail((64, 64))
    thumbnail.save(small, "JPEG", quality=70)
    exif = exif_block(small.getvalue())

    def segment(marker, payload):
        return bytes((0xFF, marker)) + struct.pack(">H", len(payload) + 2) + payload

    blocks = [
        segment(0xE1, b"Exif\0\0" + exif),
        segment(0xE1, b"http://ns.adobe.com/xap/1.0/\0" + XMP),
        segment(0xE2, b"ICC_PROFILE\0\x01\x01" + profile),
        segment(0xED, b"Photoshop 3.0\x008BIM\x04\x04\0\0" + struct.pack(">I", len(IPTC)) + IPTC),
        segment(0xE7, b"ACME\0private data"),
        segment(0xFE, b"a comment"),
    ]
    pictures = io.BytesIO()
    large.save(pictures, "MPO", save_all=True, append_images=[large.convert("L").convert("RGB")])
    data = pictures.getvalue()
    # After the first segment: the pictures that follow stay where the MPF
    # segment, which moves with them, says.
    at = 4 + struct.unpack_from(">H", data, 4)[0]
    (directory / "full.jpg").write_bytes(data[:at] + b"".join(blocks) + data[at:] + VIDEO)

    def chunk(kind, payload):
        return (struct.pack(">I", len(payload)) + kind + payload
                + struct.pack(">I", zlib.crc32(kind + payload)))

    plain = io.BytesIO()
    large.save(plain, "PNG")
    data = plain.getvalue()
    extra = [
        chunk(b"iCCP", b"name\0\0" + zlib.compress(profile)),
        chunk(b"pHYs", struct.pack(">IIB", 11811, 5906, 1)),
        chunk(b"cICP", bytes((1, 13, 0, 1))),
        chunk(b"eXIf", exif),
        chunk(b"iTXt", b"XML:com.adobe.xmp\0\0\0\0\0" + XMP),
        chunk(b"tEXt", b"Author\0someone"),
        chunk(b"zTXt", b"Comment\0\0" + zlib.compress(b"packed")),
        chunk(b"tIME", bytes((7, 234, 11, 29, 10, 0, 0))),
        chunk(b"prVt", b"safe to copy"),
        chunk(b"prVT", b"unsafe to copy"),
    ]
    after = chunk(b"tEXt", b"Late\0after the pixels")
    # The header chunk takes the first 33 bytes, and the end chunk the last 12.
    (directory / "full.png").write_bytes(
        data[:33] + b"".join(extra) + data[33:-12] + after + data[-12:])

    tags = TiffImagePlugin.ImageFileDirectory_v2()
    for tag, value in ((270, "a description"), (315, "an artist"), (33432, "a copyright")):
        tags[tag] = value
    for tag, kind, value in ((700, 1, XMP), (33723, 7, IPTC), (34675, 7, profile),
                             (65000, 7, b"private to a program")):
        tags[tag] = value
        tags.tagtype[tag] = kind
    large.save(directory / "full.tif", "TIFF", tiffinfo=tags)


FORMATS = {"png": png, "jpg": jpeg, "bmp": bmp, "tga": tga, "tif": tif, "gif": gif, "webp": webp, "dds": dds, "apng": apng,
           "metadata": metadata}


if __name__ == "__main__":
    # The formats named, or all of them.
    for name in sys.argv[1:] or FORMATS:
        FORMATS[name]()
    print(sum(1 for path in ROOT.rglob("*") if path.suffix != ".rgba" and path.is_file()), "images")
