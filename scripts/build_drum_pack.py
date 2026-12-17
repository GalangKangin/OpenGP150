#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-only
"""Downloads CC0 1.0 Virtuosity Drums samples, normalizes & trims to 48 kHz mono G.711 u-law,
and generates crates/opengp150-core/assets/drum_kit_cc0.ulaw + crates/opengp150-core/src/drum_kit_data.rs."""

from __future__ import annotations

import math
import os
import struct
import subprocess
import tempfile
import urllib.parse
import urllib.request
from pathlib import Path

BASE_URL = "https://raw.githubusercontent.com/sfzinstruments/virtuosity_drums/master/Samples/"
SALAMANDER_KICK_URL = "https://raw.githubusercontent.com/studiorack/salamander-drumkit/master/Samples/kick2_OH_FF_1.flac"
SAMPLE_RATE = 48_000

KICK_AF = (
    "highpass=f=38,"
    "equalizer=f=62:t=q:w=1.2:g=5.0,"
    "equalizer=f=280:t=q:w=1.0:g=-8.0,"
    "equalizer=f=3600:t=q:w=1.3:g=10.5,"
    "equalizer=f=6200:t=q:w=1.5:g=4.5,"
    "acompressor=threshold=0.16:ratio=4.5:attack=2:release=55:makeup=2"
)

# (const_name, duration_sec, [(rel_or_full_url, mix_weight), ...], optional_ffmpeg_af)
KIT_SPEC = [
    ("SAMPLE_KICK", 0.26, [(SALAMANDER_KICK_URL, 1.0)], KICK_AF),
    ("SAMPLE_SNARE", 0.36, [("snaremic/snare/snaremic_snare_center_vl14.flac", 0.70), ("oh/snare/oh_snare_center_vl14.flac", 0.30)], None),
    ("SAMPLE_RIMSHOT", 0.24, [("snaremic/snare/snaremic_snare_rimshot_vl9.flac", 0.70), ("oh/snare/oh_snare_rimshot_vl9.flac", 0.30)], None),
    ("SAMPLE_HH_CLOSED", 0.15, [("oh/hh/oh_hh_closed_vl4_rr1.flac", 1.0)], None),
    ("SAMPLE_HH_OPEN", 0.48, [("oh/hh/oh_hh_open_vl3_rr1.flac", 1.0)], None),
    ("SAMPLE_RIDE", 0.62, [("oh/ride/oh_ride_ride_vl3_rr1.flac", 1.0)], None),
    ("SAMPLE_CRASH", 0.85, [("oh/crash/oh_crash_crash_vl3_rr1.flac", 1.0)], None),
    ("SAMPLE_TOM_HI", 0.36, [("oh/htom/oh_htom_center_vl14.flac", 1.0)], None),
    ("SAMPLE_TOM_LO", 0.42, [("oh/ltom/oh_ltom_center_vl14.flac", 1.0)], None),
    ("SAMPLE_CLAVE", 0.09, [("perc/close/claves/Claves1_Hit_v3_rr1_Close.wav", 1.0)], None),
    ("SAMPLE_COWBELL", 0.16, [("perc/close/cowbell/Cowbell1_Normal_v2_rr1_Close.wav", 1.0)], None),
]


def find_ffmpeg() -> str:
    for cand in ("/opt/homebrew/bin/ffmpeg", "ffmpeg"):
        try:
            subprocess.run([cand, "-version"], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, check=True)
            return cand
        except Exception:
            pass
    raise RuntimeError("ffmpeg not found in PATH or /opt/homebrew/bin/ffmpeg")


def decode_to_f32le(ffmpeg_bin: str, src_path: Path, af_filter: str | None = None) -> list[float]:
    cmd = [
        ffmpeg_bin,
        "-v", "error",
        "-i", str(src_path),
    ]
    if af_filter:
        cmd.extend(["-af", af_filter])
    cmd.extend([
        "-ac", "1",
        "-ar", str(SAMPLE_RATE),
        "-f", "f32le",
        "pipe:1",
    ])
    res = subprocess.run(cmd, stdout=subprocess.PIPE, check=True)
    raw = res.stdout
    n = len(raw) // 4
    return list(struct.unpack(f"<{n}f", raw[: n * 4]))


def remove_dc(samples: list[float]) -> list[float]:
    if not samples:
        return samples
    mean = sum(samples) / len(samples)
    return [x - mean for x in samples]


def find_onset(samples: list[float], frac: float = 0.015) -> int:
    peak = max((abs(x) for x in samples), default=0.0)
    if peak <= 1e-6:
        return 0
    thresh = peak * frac
    for i, x in enumerate(samples):
        if abs(x) >= thresh:
            return max(0, i - 24)
    return 0


def encode_ulaw_byte(x: float) -> int:
    pcm = int(round(max(-1.0, min(1.0, x)) * 32767.0))
    sign = 0x80 if pcm < 0 else 0x00
    mag = -pcm if pcm < 0 else pcm
    if mag > 32635:
        mag = 32635
    mag += 0x84
    exp = max(0, min(7, mag.bit_length() - 8))
    mantissa = (mag >> (exp + 3)) & 0x0F
    return (~(sign | (exp << 4) | mantissa)) & 0xFF


def decode_ulaw_byte(u: int) -> float:
    u = (~u) & 0xFF
    sign = u & 0x80
    exp = (u >> 4) & 0x07
    mant = u & 0x0F
    t = (((mant << 3) + 0x84) << exp) - 0x84
    pcm = -t if sign else t
    return pcm / 32768.0


def dft_band_rms(samples: list[float], f_lo: float, f_hi: float) -> float:
    n = len(samples)
    if n == 0:
        return 0.0
    k_lo = max(1, int(round(f_lo * n / SAMPLE_RATE)))
    k_hi = min(n // 2, int(round(f_hi * n / SAMPLE_RATE)))
    tot = 0.0
    for k in range(k_lo, k_hi + 1):
        w = 2.0 * math.pi * k / n
        re = sum(samples[i] * math.cos(w * i) for i in range(n))
        im = sum(samples[i] * math.sin(w * i) for i in range(n))
        tot += (re * re + im * im) / (n * n)
    return math.sqrt(tot)


def process_hit(
    ffmpeg_bin: str,
    cache_dir: Path,
    layers: list[tuple[str, float]],
    dur_sec: float,
    af_filter: str | None = None,
) -> tuple[bytes, list[float]]:
    target_len = int(round(dur_sec * SAMPLE_RATE))
    tracks: list[tuple[list[float], float]] = []
    for src_spec, weight in layers:
        if src_spec.startswith("http://") or src_spec.startswith("https://"):
            url = src_spec
            local_name = src_spec.split("/")[-1]
        else:
            url = BASE_URL + urllib.parse.quote(src_spec)
            local_name = src_spec.replace("/", "__")
        local = cache_dir / local_name
        if not local.exists():
            print(f"Downloading {local_name}...")
            urllib.request.urlretrieve(url, local)
        pcm = remove_dc(decode_to_f32le(ffmpeg_bin, local, af_filter))
        onset = find_onset(pcm, 0.015)
        tracks.append((pcm[onset:], weight))

    mixed = [0.0] * target_len
    for pcm, weight in tracks:
        n = min(target_len, len(pcm))
        for i in range(n):
            mixed[i] += pcm[i] * weight

    mixed = remove_dc(mixed)
    fade_in = min(12, target_len)
    for i in range(fade_in):
        g = 0.5 * (1.0 - math.cos(math.pi * (i + 1) / fade_in))
        mixed[i] *= g

    fade_out = min(target_len, max(256, int(round(target_len * 0.20))))
    fo_start = target_len - fade_out
    for i in range(fade_out):
        g = 0.5 * (1.0 + math.cos(math.pi * (i + 1) / fade_out))
        mixed[fo_start + i] *= g
    mixed[-1] = 0.0

    peak = max((abs(x) for x in mixed), default=0.0)
    if peak <= 1e-6:
        raise RuntimeError(f"Silent output for {layers}")
    scale = 0.94 / peak
    scaled = [x * scale for x in mixed]
    out = bytes(encode_ulaw_byte(x) for x in scaled)
    assert abs(decode_ulaw_byte(out[-1])) < 1e-4, "Tail must decay to zero"
    return out, scaled


def main() -> None:
    root = Path(__file__).resolve().parent.parent
    core_dir = root / "crates" / "opengp150-core"
    assets_dir = core_dir / "assets"
    assets_dir.mkdir(parents=True, exist_ok=True)
    ulaw_path = assets_dir / "drum_kit_cc0.ulaw"
    rs_path = core_dir / "src" / "drum_kit_data.rs"

    ffmpeg_bin = find_ffmpeg()
    blob = bytearray()
    ranges: list[tuple[str, int, int]] = []

    with tempfile.TemporaryDirectory(prefix="gp150_drum_cache_") as tmp:
        cache_dir = Path(tmp)
        for name, dur_sec, layers, af_filter in KIT_SPEC:
            hit_bytes, decoded = process_hit(ffmpeg_bin, cache_dir, layers, dur_sec, af_filter)
            off = len(blob)
            blob.extend(hit_bytes)
            ranges.append((name, off, len(hit_bytes)))
            print(f"  {name:16s} off={off:6d} len={len(hit_bytes):6d} ({dur_sec:.2f}s)")
            if name == "SAMPLE_KICK":
                head = decoded[:1440]  # 30 ms transient
                e_sub = dft_band_rms(head, 50.0, 110.0)
                e_box = dft_band_rms(head, 200.0, 450.0)
                e_clk = dft_band_rms(head, 2500.0, 7000.0)
                print(f"    Kick 30ms DFT: sub(50-110Hz)={e_sub:.4f} box(200-450Hz)={e_box:.4f} click(2.5-7kHz)={e_clk:.4f}")

    ulaw_path.write_bytes(bytes(blob))
    print(f"Wrote {ulaw_path} ({len(blob)} bytes)")

    lut = [decode_ulaw_byte(i) for i in range(256)]
    lines = [
        "// SPDX-License-Identifier: GPL-3.0-only",
        "// Auto-generated by scripts/build_drum_pack.py from CC0 1.0 Virtuosity Drums samples.",
        "// NOTE: Must remain in default XIP .rodata (NEVER .rodata.itcm).",
        "",
        f"pub const DRUM_SAMPLE_COUNT: usize = {len(ranges)};",
        "",
    ]
    for idx, (name, _, _) in enumerate(ranges):
        lines.append(f"pub const {name}: u8 = {idx};")
    lines.extend([
        "",
        "pub const DRUM_KIT_ULAW: &[u8] = include_bytes!(\"../assets/drum_kit_cc0.ulaw\");",
        "",
        "pub const DRUM_SAMPLE_RANGES: [(u32, u32); DRUM_SAMPLE_COUNT] = [",
    ])
    for name, off, length in ranges:
        lines.append(f"    ({off}, {length}), // {name}")
    lines.extend([
        "];",
        "",
        "#[rustfmt::skip]",
        "#[allow(clippy::excessive_precision)]",
        "pub const ULAW_TO_F32: [f32; 256] = [",
    ])
    for row in range(0, 256, 8):
        chunk = ", ".join(f"{lut[row + c]:.8f}f32" for c in range(8))
        lines.append(f"    {chunk},")
    lines.append("];")
    lines.append("")

    rs_path.write_text("\n".join(lines), encoding="utf-8")
    print(f"Wrote {rs_path}")


if __name__ == "__main__":
    main()
