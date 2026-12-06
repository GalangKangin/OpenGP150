#!/usr/bin/env python3
"""Zero-dependency OpenGP150 obsidian-and-orange pulse icon generator."""
import math
import os
import shutil
import struct
import subprocess
import zlib
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
ASSETS = ROOT / "assets"
ANDROID_RES = ROOT / "android" / "app" / "src" / "main" / "res"
DOCS = ROOT / "docs"

SEGS = [
    ((230.0, 512.0), (352.0, 512.0)),
    ((352.0, 512.0), (424.0, 316.0)),
    ((424.0, 316.0), (516.0, 708.0)),
    ((516.0, 708.0), (606.0, 432.0)),
    ((606.0, 432.0), (664.0, 512.0)),
    ((664.0, 512.0), (794.0, 512.0)),
]
PULSE_RADIUS = 31.0  # stroke-width 62 in 1024x1024 space


def sd_rounded_rect(px: float, py: float, x0: float, y0: float, size: float, rad: float) -> float:
    half = size * 0.5
    qx = abs(px - (x0 + half)) - (half - rad)
    qy = abs(py - (y0 + half)) - (half - rad)
    out = math.hypot(max(qx, 0.0), max(qy, 0.0))
    return out + min(max(qx, qy), 0.0) - rad


def dist_to_pulse(px: float, py: float) -> float:
    best = 1e9
    for (ax, ay), (bx, by) in SEGS:
        vx, vy = bx - ax, by - ay
        wx, wy = px - ax, py - ay
        denom = vx * vx + vy * vy
        t = max(0.0, min(1.0, (wx * vx + wy * vy) / denom)) if denom > 0.0 else 0.0
        d = math.hypot(wx - t * vx, wy - t * vy)
        if d < best:
            best = d
    return best


def encode_png(rgba: bytearray, w: int, h: int) -> bytes:
    stride = w * 4
    raw = bytearray()
    for y in range(h):
        raw.append(0)
        raw.extend(rgba[y * stride : (y + 1) * stride])

    def chunk(tag: bytes, data: bytes) -> bytes:
        return struct.pack(">I", len(data)) + tag + data + struct.pack(">I", zlib.crc32(tag + data) & 0xFFFFFFFF)

    ihdr = struct.pack(">IIBBBBB", w, h, 8, 6, 0, 0, 0)
    return b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", ihdr) + chunk(b"IDAT", zlib.compress(bytes(raw), 9)) + chunk(b"IEND", b"")


def render_master(size: int, padded: bool, circle_mask: bool = False) -> bytearray:
    buf = bytearray(size * size * 4)
    if padded:
        x0, box_sz, rx, rim_w = 100.0, 824.0, 185.0, 6.0
        glow_r = 460.0
    else:
        x0, box_sz, rx, rim_w = 0.0, 1024.0, 200.0, 8.0
        glow_r = 490.0

    scale = 1024.0 / size
    aa = max(1.0, scale * 0.9)
    stroke_r = max(PULSE_RADIUS, scale * 1.15)  # preserve crisp pulse at 16px

    for py_i in range(size):
        cy = (py_i + 0.5) * scale
        for px_i in range(size):
            cx = (px_i + 0.5) * scale
            if circle_mask:
                sd = math.hypot(cx - 512.0, cy - 512.0) - 510.0
            else:
                sd = sd_rounded_rect(cx, cy, x0, x0, box_sz, rx)

            cov = max(0.0, min(1.0, 0.5 - sd / aa))
            if cov <= 0.0:
                continue

            # Matte obsidian vertical gradient #171B20 -> #0B0D10
            gy = max(0.0, min(1.0, (cy - x0) / box_sz))
            r = 23.0 + (11.0 - 23.0) * gy
            g = 27.0 + (13.0 - 27.0) * gy
            b = 32.0 + (16.0 - 32.0) * gy

            # Faint #F2541B (16%) radial center glow
            gd = math.hypot(cx - 512.0, cy - 512.0) / glow_r
            if gd < 1.0:
                ga = 0.16 * (1.0 - gd * gd)
                r = r * (1.0 - ga) + 242.0 * ga
                g = g * (1.0 - ga) + 84.0 * ga
                b = b * (1.0 - ga) + 27.0 * ga

            # Hairline rim #262C34 inside tile edge
            if -rim_w <= sd <= 0.5:
                ra = max(0.0, min(1.0, 1.0 - abs(sd + rim_w * 0.5) / (rim_w * 0.6)))
                r = r * (1.0 - ra) + 38.0 * ra
                g = g * (1.0 - ra) + 44.0 * ra
                b = b * (1.0 - ra) + 52.0 * ra

            # Orange #F2541B pulse mark
            dp = dist_to_pulse(cx, cy) - stroke_r
            pc = max(0.0, min(1.0, 0.5 - dp / aa))
            if pc > 0.0:
                r = r * (1.0 - pc) + 242.0 * pc
                g = g * (1.0 - pc) + 84.0 * pc
                b = b * (1.0 - pc) + 27.0 * pc

            off = (py_i * size + px_i) * 4
            buf[off] = max(0, min(255, int(round(r))))
            buf[off + 1] = max(0, min(255, int(round(g))))
            buf[off + 2] = max(0, min(255, int(round(b))))
            buf[off + 3] = max(0, min(255, int(round(255.0 * cov))))
    return buf


def box_downsample(hi: bytearray, hi_sz: int, out_sz: int) -> bytearray:
    if hi_sz == out_sz:
        return hi
    step = hi_sz // out_sz
    out = bytearray(out_sz * out_sz * 4)
    inv = 1.0 / (step * step)
    for y in range(out_sz):
        for x in range(out_sz):
            sr = sg = sb = sa = 0
            for dy in range(step):
                row_off = ((y * step + dy) * hi_sz + x * step) * 4
                for dx in range(step):
                    o = row_off + dx * 4
                    a = hi[o + 3]
                    sr += hi[o] * a
                    sg += hi[o + 1] * a
                    sb += hi[o + 2] * a
                    sa += a
            oo = (y * out_sz + x) * 4
            if sa > 0:
                out[oo] = min(255, int(round(sr / sa)))
                out[oo + 1] = min(255, int(round(sg / sa)))
                out[oo + 2] = min(255, int(round(sb / sa)))
                out[oo + 3] = min(255, int(round(sa * inv)))
    return out


def render_ss(size: int, padded: bool, circle_mask: bool = False) -> bytes:
    ss = 1 if size >= 256 else 2
    hi = render_master(size * ss, padded, circle_mask)
    return encode_png(box_downsample(hi, size * ss, size), size, size)


def write_ico(path: Path, png_map: dict[int, bytes]) -> None:
    sizes = sorted(png_map)
    hdr = struct.pack("<HHH", 0, 1, len(sizes))
    entries = bytearray()
    offset = 6 + 16 * len(sizes)
    blobs = bytearray()
    for sz in sizes:
        png = png_map[sz]
        dim = 0 if sz >= 256 else sz
        entries.extend(struct.pack("<BBBBHHII", dim, dim, 0, 0, 1, 32, len(png), offset))
        blobs.extend(png)
        offset += len(png)
    path.write_bytes(hdr + bytes(entries) + bytes(blobs))


def main() -> None:
    ASSETS.mkdir(parents=True, exist_ok=True)
    DOCS.mkdir(parents=True, exist_ok=True)

    # 1. Desktop 1024px macOS padded + AppIcon.icns
    desk_1024 = render_ss(1024, padded=True)
    (ASSETS / "icon-desktop-1024.png").write_bytes(desk_1024)

    iconset = ASSETS / "OpenGP150.iconset"
    if iconset.exists():
        shutil.rmtree(iconset)
    iconset.mkdir()
    icns_specs = [
        ("icon_16x16.png", 16),
        ("icon_16x16@2x.png", 32),
        ("icon_32x32.png", 32),
        ("icon_32x32@2x.png", 64),
        ("icon_128x128.png", 128),
        ("icon_128x128@2x.png", 256),
        ("icon_256x256.png", 256),
        ("icon_256x256@2x.png", 512),
        ("icon_512x512.png", 512),
        ("icon_512x512@2x.png", 1024),
    ]
    icns_cache: dict[int, bytes] = {1024: desk_1024}
    for fname, sz in icns_specs:
        if sz not in icns_cache:
            icns_cache[sz] = render_ss(sz, padded=True)
        (iconset / fname).write_bytes(icns_cache[sz])
    subprocess.run(["iconutil", "-c", "icns", str(iconset), "-o", str(ASSETS / "AppIcon.icns")], check=True)
    shutil.rmtree(iconset)

    # 2. Windows multi-size icon.ico + runtime window 256px PNG
    ico_sizes = [16, 24, 32, 48, 64, 128, 256]
    sq_cache: dict[int, bytes] = {sz: render_ss(sz, padded=False) for sz in ico_sizes}
    write_ico(ASSETS / "icon.ico", sq_cache)
    (ASSETS / "icon-window-256.png").write_bytes(sq_cache[256])

    # 3. Android legacy mipmaps (launcher + circular round)
    mip_sizes = {"mdpi": 48, "hdpi": 72, "xhdpi": 96, "xxhdpi": 144, "xxxhdpi": 192}
    for dpi, sz in mip_sizes.items():
        d = ANDROID_RES / f"mipmap-{dpi}"
        d.mkdir(parents=True, exist_ok=True)
        (d / "ic_launcher.png").write_bytes(render_ss(sz, padded=False, circle_mask=False))
        (d / "ic_launcher_round.png").write_bytes(render_ss(sz, padded=False, circle_mask=True))

    # 4. Web favicon & Apple touch icon
    shutil.copyfile(ASSETS / "icon-square.svg", DOCS / "favicon.svg")
    (DOCS / "apple-touch-icon.png").write_bytes(render_ss(180, padded=False))
    print("Generated all OpenGP150 icons cleanly.")


if __name__ == "__main__":
    main()
