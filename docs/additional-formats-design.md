# Additional formats: proposal

Status: **approved by the project owner on December 10, 2026**, with the answers in [Decisions](#decisions): five formats planned, **HEIC pending** (since December 23, 2026, as an optional plugin: decision 3). WebP, DDS, JPEG XL, and JPEG XR delivered and signed off the same day; **AVIF pending** (decision 6).

The roadmap's **Additional formats** item adds DDS, WebP, AVIF, JPEG XL, and JPEG XR now, and HEIC/HEIF later, the six families of the Paint.NET 5.2 Open dialog that OpenPaintR does not handle yet. Each format becomes a codec in the [format registry](codec-design.md), as the [common formats](common-formats-design.md) did.

## What Paint.NET 5.2 does

Surveyed on Paint.NET 5.2.1 under Windows 11 on December 10, 2026. All six families are offered in both **Open** and **Save As**. The save dialogs and their defaults:

| Format | Paint.NET's options (default) | Notes |
| --- | --- | --- |
| WebP (`.webp`) | Preset: Default, Picture, Photo, Drawing, Icon, Text (Photo); Quality 0–100 (95); Effort 0–9 (7); Lossless (off) | libwebp 1.6.0 |
| DDS (`.dds`) | 30 pixel formats, from BC1 to BC7, uncompressed 8-bit layouts, 16-bit layouts, and R32 float (BC1, linear); error-diffusion dithering (on); BC6H/BC7 speed: Fast, Medium, Slow (Medium); error metric: Perceptual or Uniform (Perceptual); cube map from a crossed image (off); generate mipmaps (off), with a filter of 8 (Bicubic) and gamma correction | DdsFileTypePlus 1.12 |
| JPEG XL (`.jxl`) | Quality 0–100 (90); Lossless (off); Effort 1–9 (7) | libjxl 0.13 |
| AVIF (`.avif`) | Quality 0–100 (85); Lossless (off); lossless alpha (on); encoder preset: Fast, Medium, Slow, Very Slow (Fast); chroma 4:2:0, 4:2:2, 4:4:4 (4:2:2); keep tile size (on); premultiplied alpha (off) | AOM 3.15 |
| HEIC (`.heic`, `.heif`, `.hif`) | Quality 0–100 (90) | Windows' own codec. **Drops transparency**: the image is composited over white |
| JPEG XR (`.jxr`, `.wdp`, `.wmp`) | Quality 0–100 (90); bit depth: Auto-detect, 32-bit, 24-bit (Auto-detect) | Windows' own codec |

Twelve files saved with these defaults, from `source.png` and the transparent `edge-alpha.png`, are the read references below.

## Library: JFLib 0.2.2

JFLib, which already provides PDN, JPEG, BMP, TGA, TIFF, and GIF, publishes a codec for each of the six formats:

| Crate | Lines | Reads | Writes |
| --- | --- | --- | --- |
| `jflib-img-webp` | 9,600 | Lossy and lossless, alpha, ICC, EXIF, XMP; first frame of an animation | Lossy (libwebp's presets) and lossless, effort 1–9 |
| `jflib-img-dds` | 5,100 | Legacy and DX10 headers, BC1–BC7 and most uncompressed layouts; mipmaps as frames; a cube map as a cross | BC1–BC7, uncompressed layouts, mipmaps with five filters, cube maps from a cross, perceptual or uniform error |
| `jflib-img-jxl` | 14,900 | The whole of ISO/IEC 18181: lossless and lossy, animation, ICC, EXIF, XMP | A compact writer (fixed predictor, 8 × 8 DCT) |
| `jflib-img-jxl-enc` | 13,900 | — | The full encoder, a port of libjxl's, effort 1–9 |
| `jflib-img-avif`, `jflib-img-av1` | 600 + 18,600 | 8 to 12 bits, any chroma, grids, alpha, film grain | One AV1 key frame, 4:2:0 or 4:4:4, lossless, alpha |
| `jflib-img-heif`, `jflib-img-hevc` | 3,000 + 5,500 | HEVC pictures and grids, alpha, crop and rotation | HEIC in 512-pixel tiles, 4:2:0 or 4:4:4, lossless, alpha |
| `jflib-img-jxr` | 6,400 | Every bit depth, alpha, CMYK, resolution, orientation | 24- or 32-bit, lossy or lossless, 4:4:4, 4:2:2, or 4:2:0 |

Every one forbids `unsafe` code, has no build script, and carries licenses that [`deny.toml`](../deny.toml) already allows (MIT or Apache-2.0, with BSD-2-Clause, BSD-3-Clause, or MIT for the code they derive from). Their notices (libwebp, libjxl, libaom or dav1d, jxrlib) join [THIRD-PARTY-NOTICES.md](../THIRD-PARTY-NOTICES.md).

**Version.** The six codecs exist only at 0.2.2, and JFLib's crates move together, so the whole family moves from 0.2.1 to 0.2.2. Measured: with every JFLib crate at 0.2.2, the workspace's 606 tests pass, golden files included, except the credits list, which lists versions.

### What was measured

A separate program, not committed. Independent decoders: libwebp and libavif (through Pillow 13), jxrlib (`JxrDecApp`), Pillow's DDS reader, and Paint.NET 5.2 itself.

**Reading.** Files written by other programs, compared with an independent decoder:

| Format | Result |
| --- | --- |
| WebP (libwebp, lossy and lossless, with alpha; Paint.NET's files) | Identical to libwebp |
| AVIF (libavif 8-bit, lossy and lossless; Paint.NET's files) | Within 2 levels of libavif (YUV-to-RGB rounding) |
| DDS (Paint.NET's BC1 files) | Within 1 level of Pillow |
| JPEG XR (Paint.NET's files) | Identical to jxrlib |
| JPEG XL (Paint.NET's files) | Within 1 level of Paint.NET's own decoding |
| HEIC (Paint.NET's files) | **Wrong colors**: 4.6 to 13.5 levels from the source on average, where Paint.NET's decoding is within 0.9 to 1.4. Windows writes no `colr` box, and JFLib then converts YCbCr with another matrix than Windows does (the two decodings differ by a linear color transform). Files with a `colr` box, such as JFLib's own, read correctly |

Paint.NET's AVIF decoding differs from both JFLib and libavif by up to 51 levels on a few pixels (mean under 1); JFLib agrees with libavif, the reference implementation.

**Writing.** Files written by JFLib from a 2560 × 1440 noisy photograph and a 128 × 128 transparent test image, read back by an independent decoder. Times are one run, indicative:

| Format, option | Read back by | Result | Size, KiB | Time, ms |
| --- | --- | --- | --- | --- |
| WebP lossless | libwebp | Exact, alpha kept | 6,963 (libwebp 6,942) | 985 (816) |
| WebP quality 90 | libwebp | 30.2 dB (libwebp 30.2) | 842 (830) | 629 (281) |
| AVIF quality 90 | libavif | 29.9 dB | 1,427 (libavif 1,134) | 1,361 (341) |
| AVIF lossless | libavif | Exact, alpha kept | 6,716 | 2,899 |
| JPEG XR quality 90 | jxrlib | 43.8 dB, alpha kept | 3,944 | 236 |
| JPEG XR lossless | jxrlib | Exact | 7,059 | 220 |
| DDS BC1 / BC3 / BC7 | Pillow | 31.9 / 31.7 / 36.7 dB; BC1 keeps one bit of alpha | 1,800 / 3,600 / 3,600 | 23 / 23 / 231 |
| JPEG XL quality 90, effort 7 (full encoder) | JFLib | 30.1 dB | 537 (compact writer: 919) | 323 |
| JPEG XL lossless, effort 7 (full encoder) | JFLib | Exact | 6,673 | 1,317 |
| HEIC quality 90 | JFLib | 29.7 dB | 1,331 | 360 |
| HEIC lossless | JFLib | Exact, alpha kept | 7,549 | 448 |

**Read by Paint.NET 5.2.** All 28 files JFLib wrote (both test images, each format, lossy and lossless, four DDS layouts) open in Paint.NET without a warning. Lossless files and DDS come back identical; lossy WebP and JPEG XR identical to JFLib's own decoding; JPEG XL within 1 level; AVIF and HEIC within Paint.NET's decoder differences above. **HEIC transparency is ignored by Windows' decoder**: Paint.NET shows the file opaque, with the colors hidden under transparent pixels.

**Damaged files.** 22,000 altered files (bytes replaced, flipped, or cut) built from the 40 files above, decoded in the same process: **no panic, no case over 0.1 second**, and at most 140 MiB of memory (JPEG XR).

## Behavior of each format

Options follow Paint.NET's names, ranges, and defaults where JFLib can honor them. Where it cannot, the table says what is offered instead.

| Format | Opens | Saves with options | Not offered (JFLib cannot) | Reported as lost |
| --- | --- | --- | --- | --- |
| WebP | Lossy, lossless, alpha; the first frame of an animation | Preset (Photo), Quality 0–100 (95), Effort 0–9 (7; 0 writes as 1, JFLib's 0 meaning its default), Lossless | — | Layers; image detail when lossy; when reading, animation |
| DDS | Every layout JFLib reads; the first mipmap level; a cube map as a cross; the first element of an array; float layouts (BC6H, half and single floats) clamped to 0–1 | 24 of Paint.NET's 30 layouts (BC1 by default); BC6H/BC7 speed (Medium); error metric (Perceptual); cube map from a 4 × 3 cross; mipmaps with Bicubic, Bilinear, Lanczos, Fant, or Nearest Neighbor; gamma correction comes with the sRGB layouts | Error-diffusion dithering; Bicubic (Smooth), Bilinear (Low Quality), and Adaptive (Sharp) filters; BC3 RXGB, BC4 ATI1, BC5 ATI2, R8G8B8X8, signed R8G8, and R32 float layouts | Layers; image detail with block compression and reduced layouts; transparency with BC1 and B5G5R5A1 (one bit) and layouts without alpha; when reading, mipmaps, other faces, and float range |
| JPEG XL | Everything; the first frame of an animation; bit depths above 8 reduced | Quality 0–100 (90), Lossless, Effort 1–9 (7) | — | Layers; image detail when lossy; when reading, animation and bit depth |
| AVIF | 8 to 12 bits, grids, alpha | Quality 0–100 (85), Lossless, chroma 4:2:0 or 4:4:4 (4:2:0) | Encoder preset; chroma 4:2:2; lossy alpha; premultiplied alpha; tile size | Layers; image detail when lossy; when reading, bit depth |
| HEIC | HEVC pictures and grids, alpha; files without a `colr` box need the fix in decision 3 | Not planned since December 23, 2026 (decision 3); before, Quality 0–100 (90), background color (white) | — | When reading, bit depth |
| JPEG XR | Every variant JFLib reads | Quality 0–100 (90; 100 is lossless, as in Windows' encoder), bit depth: Auto-detect, 32-bit, 24-bit (flattened onto white) | — | Layers; EXIF; image detail when lossy; transparency at 24 bits; when reading, bit depth |

Notes on single formats:

- **DDS.** JFLib, like DirectXTex, refuses DX10 headers with an array size of 0, which Pillow writes for BC3 and BC5; those files are not references. Pillow does not read R8G8 or the sRGB layouts, so the independent check of written files skips them; Paint.NET 5.2 reads them. Paint.NET 5.2 opened all 50 test files OpenPaintR wrote (28 DDS, 8 JPEG XL, 8 JPEG XR, 6 WebP) without a warning, within 1 level of OpenPaintR's own reading, except one known difference: for BC5 Signed, which stores only red and green, Paint.NET fills the absent blue channel with 128 (zero in the signed range) and JFLib with 0.
- **JPEG XL.** Lossy files write an sRGB ICC profile as JPEG XL's built-in sRGB encoding, as libjxl does: the colors are the same, the profile's bytes are not kept. Other profiles are kept. JFLib's worker threads have fixed 1 MB stacks, which the unoptimized full encoder overflows, so the workspace optimizes `jflib-img-jxl-enc` and `jflib-simd` in development builds too; release builds are unaffected.
- **AVIF.** `jflib-img-avif` reads through `jflib-img-heif`, which depends on `jflib-img-hevc` with no feature to leave it out. Adding AVIF would therefore ship JFLib's HEVC decoder in OpenPaintR, unused, even though HEIC stays out; AVIF is left out for now (decision 6).

Shared rules:

- **Quality 0.** Paint.NET's range starts at 0; JFLib's at 1, its 0 meaning "default". OpenPaintR offers 0–100 and writes 0 as 1.
- **HEIC transparency.** Windows' decoder ignores an alpha plane and shows the hidden colors, so OpenPaintR does what Paint.NET does: a background color (white by default) behind transparent pixels, as for JPEG, and transparency listed as lost.
- **Bit depth** above 8 is reduced on opening and listed as a loss, until the document model holds more (the roadmap's high bit depth item).
- **Metadata.** Resolution, ICC profiles, EXIF, and XMP are read and written as the [color and metadata design](color-metadata-design.md) does for the common formats, where the format holds them.

## Patents

Not legal advice; what is publicly known:

- **WebP, JPEG XL, JPEG XR, DDS**: royalty-free. Google grants a patent license for WebP; JPEG XL's contributors declared royalty-free licensing; Microsoft's Community Promise covers JPEG XR; the S3TC patents behind BC1–BC3 expired in 2017–2018.
- **AVIF** (AV1): royalty-free under the Alliance for Open Media's patent license. A third-party pool claims AV1 patents; members of the Alliance contest it.
- **HEIC** (HEVC): **covered by several patent pools** that charge royalties for encoders and decoders, which is why Windows sells its HEVC extension and why several Linux distributions remove HEVC from their libraries. Distributing an HEVC decoder or encoder in OpenPaintR may expose the project or its distributors to those claims.

## Delivery

| Step | Content |
| --- | --- |
| 0 | JFLib 0.2.1 → 0.2.2 for the whole family, the credits list, and the reference files with their expected pixels |
| 1 | WebP |
| 2 | DDS |
| 3 | JPEG XL, with the full encoder |
| 4 | AVIF: pending (decision 6) |
| 5 | JPEG XR |

Each step is one codec module, one line in the registry, its translation keys in every catalog, and its tests, and is offered for testing on its own.

**Crates:** `codecs` (one module per format), the workspace manifest and lock file, `gui` (credits list and translations), `translations/`. The engine, interface, and command line take the formats from the registry, unchanged. **Rules:** A3 (new dependencies, added to the architecture test's closed lists), B1, D1, D2, D4, D7 (bounded reads), E2, F1 (golden tests of the current formats stay byte-identical across the JFLib update), F3.

**Acceptance criteria**

- Every format opens Paint.NET 5.2's reference files with the pixels an independent decoder gives, within a stated tolerance for lossy ones.
- Files written by OpenPaintR open in Paint.NET 5.2, checked on Windows, and read back with an independent decoder where one exists.
- Each option changes the file as described, and each loss is listed before saving and after opening.
- Damaged and oversized files are refused with an error, never a crash, within the limits; the repeatable damaged-file test covers the six formats.
- The current formats' files stay byte-identical after the JFLib update.
- The roadmap's support matrix records each format.

## Decisions

| # | Question | Decision |
| --- | --- | --- |
| 1 | Move the whole JFLib family from 0.2.1 to 0.2.2? | Yes |
| 2 | JPEG XL: add the full encoder (`jflib-img-jxl-enc`) to honor Effort? | Yes |
| 3 | HEIC: include it despite HEVC's patent pools, and with the wrong colors of files without a `colr` box? | **Left out of the program**: no HEVC code is added. Decided on December 23, 2026: HEIC comes as an optional plugin that only reads, in a separate repository, published as source code without binaries, once phase 5E supports file codecs ([roadmap](roadmap.md#phase-4--color-formats-desktop-integration-and-performance)) |
| 4 | Accept the options JFLib cannot offer (AVIF preset and 4:2:2, DDS dithering and some filters and layouts)? | Yes, listed in the support matrix |
| 5 | HEIC transparency? | When HEIC is added, it composites over a background color (white by default), as Paint.NET does. This applied to saving, which decision 3 no longer plans |
| 6 | AVIF pulls in `jflib-img-hevc` through `jflib-img-heif`: add AVIF anyway, wait for JFLib to make HEVC optional, or skip AVIF? | **Left out for now**, pending like HEIC: no HEVC code is added |
