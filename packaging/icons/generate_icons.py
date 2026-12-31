#!/usr/bin/env python3
"""Generate all Tuxcriba icon assets from a shared vector model.

Pure Python standard library only (zlib + struct); no Pillow, Inkscape, or
ImageMagick required. Signed-distance primitives with analytic anti-aliasing
produce crisp rounded shapes at every icon size.

Outputs (relative to repository root):
  assets/icon.png                 512x512 RGBA PNG
  assets/icon.rgba                64x64 raw RGBA bytes (embedded via include_bytes!)
  assets/icon.ico                 multi-size PNG-compressed Windows ICO
  assets/icon.icns                multi-size PNG-based macOS ICNS
  assets/icons/hicolor/<N>x<N>/apps/tuxcriba.png  Linux hicolor theme icons
"""

from __future__ import annotations

import math
import struct
import zlib
from pathlib import Path

REPO_ROOT = Path(__file__).resolve().parents[2]
ASSETS = REPO_ROOT / "assets"

# Palette drawn from the bundled Ink theme (crates/tuxcriba-theme/themes/ink.toml).
INK_BG = (0x14, 0x16, 0x1A)
INK_BORDER = (0x2B, 0x30, 0x3A)
PARCHMENT = (0xE6, 0xE6, 0xE6)
INK_TEXT = (0x25, 0x2A, 0x33)
AMBER = (0xD1, 0x9A, 0x66)
AMBER_DEEP = (0xB8, 0x74, 0x32)
DIM_INK = (0xA4, 0xA8, 0xB0)


def sd_round_box(x: float, y: float, x0: float, y0: float, x1: float, y1: float, r: float) -> float:
    """Signed distance to an axis-aligned rounded rectangle."""
    cx = 0.5 * (x0 + x1)
    cy = 0.5 * (y0 + y1)
    hw = 0.5 * (x1 - x0) - r
    hh = 0.5 * (y1 - y0) - r
    qx = abs(x - cx) - hw
    qy = abs(y - cy) - hh
    outside = math.hypot(max(qx, 0.0), max(qy, 0.0))
    inside = min(max(qx, qy), 0.0)
    return outside + inside - r


def over(dst: list[int], src: tuple[int, int, int], alpha: float) -> list[int]:
    a = max(0.0, min(1.0, alpha))
    return [
        int(round(dst[0] * (1.0 - a) + src[0] * a)),
        int(round(dst[1] * (1.0 - a) + src[1] * a)),
        int(round(dst[2] * (1.0 - a) + src[2] * a)),
    ]


# (x0, y0, x1, y1, radius, color) layers composited back to front in 512-space.
# The manuscript page shows a literal first-line indent and a focus-mode active
# line in amber with surrounding lines dimmed: Tuxcriba's core writing features.
SHAPES = [
    (30, 30, 482, 482, 104, INK_BORDER),
    (36, 36, 476, 476, 98, INK_BG),
    # Bookmark ribbon peeking above the page.
    (312, 84, 342, 148, 10, AMBER),
    # Manuscript sheet.
    (140, 108, 372, 416, 22, PARCHMENT),
    # Prose lines: first line literally indented, active middle line amber,
    # surrounding lines dimmed as in focus mode.
    (192, 160, 336, 175, 7.5, INK_TEXT),
    (172, 200, 336, 215, 7.5, INK_TEXT),
    (172, 240, 336, 255, 7.5, AMBER_DEEP),
    (172, 280, 312, 295, 7.5, DIM_INK),
    (172, 320, 336, 335, 7.5, DIM_INK),
    (172, 360, 270, 375, 7.5, DIM_INK),
]


def render(size: int) -> bytes:
    scale = 512.0 / size
    # 1 output pixel in 512-space spans `scale` units; half-pixel AA width.
    aa = scale
    raw = bytearray(size * size * 4)
    pos = 0
    for py in range(size):
        y = (py + 0.5) * scale
        for px in range(size):
            x = (px + 0.5) * scale
            # Outside outer rounded square -> fully transparent.
            outer_d = sd_round_box(x, y, 30, 30, 482, 482, 104)
            if outer_d > aa:
                pos += 4
                continue
            color = [0, 0, 0]
            coverage = max(0.0, min(1.0, 0.5 - outer_d / aa))
            for x0, y0, x1, y1, r, rgb in SHAPES:
                # Fast AABB reject with AA margin.
                if x < x0 - aa or x > x1 + aa or y < y0 - aa or y > y1 + aa:
                    continue
                d = sd_round_box(x, y, x0, y0, x1, y1, r)
                a = max(0.0, min(1.0, 0.5 - d / aa))
                if a > 0.0:
                    color = over(color, rgb, a)
            raw[pos] = color[0]
            raw[pos + 1] = color[1]
            raw[pos + 2] = color[2]
            raw[pos + 3] = int(round(coverage * 255.0))
            pos += 4
    return bytes(raw)


def png_chunk(tag: bytes, data: bytes) -> bytes:
    return (
        struct.pack(">I", len(data))
        + tag
        + data
        + struct.pack(">I", zlib.crc32(tag + data) & 0xFFFFFFFF)
    )


def encode_png(size: int, rgba: bytes) -> bytes:
    stride = size * 4
    scanlines = bytearray()
    for y in range(size):
        scanlines.append(0)  # filter type None
        scanlines.extend(rgba[y * stride : (y + 1) * stride])
    ihdr = struct.pack(">IIBBBBB", size, size, 8, 6, 0, 0, 0)
    return (
        b"\x89PNG\r\n\x1a\n"
        + png_chunk(b"IHDR", ihdr)
        + png_chunk(b"IDAT", zlib.compress(bytes(scanlines), 9))
        + png_chunk(b"IEND", b"")
    )


def build_ico(pngs: list[tuple[int, bytes]]) -> bytes:
    count = len(pngs)
    header = struct.pack("<HHH", 0, 1, count)
    offset = 6 + 16 * count
    entries = bytearray()
    payload = bytearray()
    for size, data in pngs:
        w = 0 if size >= 256 else size
        h = w
        entries.extend(struct.pack("<BBBBHHII", w, h, 0, 0, 1, 32, len(data), offset))
        payload.extend(data)
        offset += len(data)
    return header + bytes(entries) + bytes(payload)


def build_icns(pngs: list[tuple[str, bytes]]) -> bytes:
    body = bytearray()
    for tag, data in pngs:
        body.extend(tag.encode("ascii"))
        body.extend(struct.pack(">I", 8 + len(data)))
        body.extend(data)
    return b"icns" + struct.pack(">I", 8 + len(body)) + bytes(body)


def main() -> None:
    ASSETS.mkdir(parents=True, exist_ok=True)
    sizes = sorted({16, 24, 32, 48, 64, 128, 256, 512})
    rgba_by_size = {s: render(s) for s in sizes}
    png_by_size = {s: encode_png(s, rgba_by_size[s]) for s in sizes}

    (ASSETS / "icon.png").write_bytes(png_by_size[512])
    raw64 = rgba_by_size[64]
    assert len(raw64) == 64 * 64 * 4 == 16384
    (ASSETS / "icon.rgba").write_bytes(raw64)

    ico_sizes = [16, 24, 32, 48, 64, 128, 256]
    (ASSETS / "icon.ico").write_bytes(
        build_ico([(s, png_by_size[s]) for s in ico_sizes])
    )

    # Standard Apple ICNS type -> pixel dimension mapping:
    # icp4=16, icp5=32, ic07=128, ic08=256, ic09=512, ic11=32 (16@2x), ic12=64 (32@2x),
    # ic13=256 (128@2x), ic14=512 (256@2x).
    icns_entries = [
        ("icp4", 16),
        ("icp5", 32),
        ("ic07", 128),
        ("ic08", 256),
        ("ic09", 512),
        ("ic11", 32),
        ("ic12", 64),
        ("ic13", 256),
        ("ic14", 512),
    ]
    (ASSETS / "icon.icns").write_bytes(
        build_icns([(tag, png_by_size[s]) for tag, s in icns_entries])
    )

    for s in sizes:
        out_dir = ASSETS / "icons" / "hicolor" / f"{s}x{s}" / "apps"
        out_dir.mkdir(parents=True, exist_ok=True)
        (out_dir / "tuxcriba.png").write_bytes(png_by_size[s])

    print(f"Generated Tuxcriba icons in {ASSETS}")


if __name__ == "__main__":
    main()
