#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-only
"""Generate smooth 4-bit anti-aliased proportional RGB565 LCD fonts from OFL Inter TTFs.

Uses macOS/Homebrew libfreetype via ctypes (zero third-party Python deps) and emits
`crates/opengp150-core/src/lcd_fonts.rs` with flash `.rodata` const tables (0 B DTCM/OCRAM).
"""

from __future__ import annotations

import ctypes
import ctypes.util
import pathlib
import sys
from dataclasses import dataclass

REPO_ROOT = pathlib.Path(__file__).resolve().parent.parent
FONTS_DIR = REPO_ROOT / "assets" / "fonts"
OUT_RS = REPO_ROOT / "crates" / "opengp150-core" / "src" / "lcd_fonts.rs"

FIRST_CH = 0x20
LAST_CH = 0x7E
NUM_CH = LAST_CH - FIRST_CH + 1

FT_LOAD_RENDER = 0x04
FT_LOAD_TARGET_NORMAL = 0x00
FT_PIXEL_MODE_GRAY = 2


class FT_Vector(ctypes.Structure):
    _fields_ = [("x", ctypes.c_long), ("y", ctypes.c_long)]


class FT_Bitmap(ctypes.Structure):
    _fields_ = [
        ("rows", ctypes.c_uint),
        ("width", ctypes.c_uint),
        ("pitch", ctypes.c_int),
        ("buffer", ctypes.POINTER(ctypes.c_ubyte)),
        ("num_grays", ctypes.c_ushort),
        ("pixel_mode", ctypes.c_ubyte),
        ("palette_mode", ctypes.c_ubyte),
        ("palette", ctypes.c_void_p),
    ]


class FT_GlyphSlotRec(ctypes.Structure):
    _fields_ = [
        ("library", ctypes.c_void_p),
        ("face", ctypes.c_void_p),
        ("next", ctypes.c_void_p),
        ("glyph_index", ctypes.c_uint),
        ("generic_data", ctypes.c_void_p),
        ("generic_finalizer", ctypes.c_void_p),
        ("metrics_width", ctypes.c_long),
        ("metrics_height", ctypes.c_long),
        ("metrics_horiBearingX", ctypes.c_long),
        ("metrics_horiBearingY", ctypes.c_long),
        ("metrics_horiAdvance", ctypes.c_long),
        ("metrics_vertBearingX", ctypes.c_long),
        ("metrics_vertBearingY", ctypes.c_long),
        ("metrics_vertAdvance", ctypes.c_long),
        ("linearHoriAdvance", ctypes.c_long),
        ("linearVertAdvance", ctypes.c_long),
        ("advance", FT_Vector),
        ("format", ctypes.c_int),
        ("bitmap", FT_Bitmap),
        ("bitmap_left", ctypes.c_int),
        ("bitmap_top", ctypes.c_int),
    ]


class FT_FaceRec(ctypes.Structure):
    _fields_ = [
        ("num_faces", ctypes.c_long),
        ("face_index", ctypes.c_long),
        ("face_flags", ctypes.c_long),
        ("style_flags", ctypes.c_long),
        ("num_glyphs", ctypes.c_long),
        ("family_name", ctypes.c_char_p),
        ("style_name", ctypes.c_char_p),
        ("num_fixed_sizes", ctypes.c_int),
        ("available_sizes", ctypes.c_void_p),
        ("num_charmaps", ctypes.c_int),
        ("charmaps", ctypes.c_void_p),
        ("generic_data", ctypes.c_void_p),
        ("generic_finalizer", ctypes.c_void_p),
        ("bbox_xMin", ctypes.c_long),
        ("bbox_yMin", ctypes.c_long),
        ("bbox_xMax", ctypes.c_long),
        ("bbox_yMax", ctypes.c_long),
        ("units_per_EM", ctypes.c_ushort),
        ("ascender", ctypes.c_short),
        ("descender", ctypes.c_short),
        ("height", ctypes.c_short),
        ("max_advance_width", ctypes.c_short),
        ("max_advance_height", ctypes.c_short),
        ("underline_position", ctypes.c_short),
        ("underline_thickness", ctypes.c_short),
        ("glyph", ctypes.POINTER(FT_GlyphSlotRec)),
    ]


def load_freetype() -> ctypes.CDLL:
    candidates = [
        "/opt/homebrew/lib/libfreetype.dylib",
        "/usr/local/lib/libfreetype.dylib",
        ctypes.util.find_library("freetype"),
    ]
    for path in candidates:
        if path and pathlib.Path(path).exists():
            return ctypes.CDLL(path)
    raise RuntimeError("libfreetype not found; install freetype via Homebrew")


@dataclass
class GlyphData:
    ch: int
    data_off: int
    width: int
    height: int
    x_off: int
    y_off: int
    advance: int
    packed: bytes


def rasterize_font(
    ft: ctypes.CDLL,
    lib: ctypes.c_void_p,
    ttf_path: pathlib.Path,
    px_height_26_6: int,
    line_height: int,
    baseline: int,
    extra_tracking: int = 0,
    gamma: float = 0.88,
) -> tuple[list[GlyphData], bytes, int]:
    face = ctypes.POINTER(FT_FaceRec)()
    err = ft.FT_New_Face(lib, str(ttf_path).encode("utf-8"), 0, ctypes.byref(face))
    if err != 0:
        raise RuntimeError(f"FT_New_Face failed ({err}) for {ttf_path}")
    try:
        err = ft.FT_Set_Char_Size(face, 0, px_height_26_6, 72, 72)
        if err != 0:
            raise RuntimeError(f"FT_Set_Char_Size failed ({err})")

        raw_glyphs: dict[int, tuple[int, int, int, int, int, list[int]]] = {}
        for ch in range(FIRST_CH, LAST_CH + 1):
            err = ft.FT_Load_Char(face, ch, FT_LOAD_RENDER | FT_LOAD_TARGET_NORMAL)
            if err != 0:
                raise RuntimeError(f"FT_Load_Char failed ({err}) for U+{ch:04X}")
            slot = face.contents.glyph.contents
            bm = slot.bitmap
            w = int(bm.width)
            h = int(bm.rows)
            pitch = int(bm.pitch)
            adv = max(1, (int(slot.advance.x) + 32) // 64 + extra_tracking)
            if ch == ord(" "):
                raw_glyphs[ch] = (0, 0, 0, 0, adv, [])
                continue

            pixels: list[int] = []
            if w > 0 and h > 0 and bm.buffer:
                for row in range(h):
                    row_off = row * pitch if pitch >= 0 else (h - 1 - row) * (-pitch)
                    for col in range(w):
                        v = bm.buffer[row_off + col]
                        if bm.pixel_mode != FT_PIXEL_MODE_GRAY:
                            v = 255 if v else 0
                        # Slight gamma lift improves perceived crispness of dark-bg light text at 10-20 px
                        if v > 0:
                            norm = pow(v / 255.0, gamma)
                            q = min(15, max(1, int(round(norm * 15.0))))
                        else:
                            q = 0
                        pixels.append(q)
            x_off = int(slot.bitmap_left)
            y_off = baseline - int(slot.bitmap_top)
            raw_glyphs[ch] = (w, h, x_off, y_off, adv, pixels)

        # Enforce fixed tabular digit advance across '0'..'9' so numeric readouts never jitter.
        digit_adv = max(raw_glyphs[c][4] for c in range(ord("0"), ord("9") + 1))

        glyphs: list[GlyphData] = []
        blob = bytearray()
        for ch in range(FIRST_CH, LAST_CH + 1):
            w, h, x_off, y_off, adv, pixels = raw_glyphs[ch]
            if ord("0") <= ch <= ord("9"):
                # Center digit ink inside the shared tabular advance cell.
                x_off += (digit_adv - adv) // 2
                adv = digit_adv
            # Clip vertically to [0, line_height) so glyphs never bleed outside row bounds.
            if h > 0 and y_off < 0:
                crop_top = -y_off
                if crop_top >= h:
                    w, h, pixels, y_off = 0, 0, [], 0
                else:
                    pixels = pixels[crop_top * w :]
                    h -= crop_top
                    y_off = 0
            if h > 0 and y_off + h > line_height:
                new_h = max(0, line_height - y_off)
                if new_h == 0:
                    w, h, pixels = 0, 0, []
                else:
                    pixels = pixels[: new_h * w]
                    h = new_h

            # Pack 4-bit alpha nibbles, 2 pixels per byte (high nibble = even pixel).
            packed = bytearray((len(pixels) + 1) // 2)
            for i in range(0, len(pixels), 2):
                hi = pixels[i] & 0x0F
                lo = (pixels[i + 1] & 0x0F) if (i + 1) < len(pixels) else 0
                packed[i // 2] = (hi << 4) | lo

            data_off = len(blob)
            blob.extend(packed)
            glyphs.append(
                GlyphData(
                    ch=ch,
                    data_off=data_off,
                    width=w,
                    height=h,
                    x_off=max(-16, min(15, x_off)),
                    y_off=max(0, min(63, y_off)),
                    advance=min(63, adv),
                    packed=bytes(packed),
                )
            )
        return glyphs, bytes(blob), digit_adv
    finally:
        ft.FT_Done_Face(face)


def fmt_byte_array(data: bytes, indent: str = "    ") -> str:
    lines: list[str] = []
    for i in range(0, len(data), 16):
        chunk = data[i : i + 16]
        lines.append(indent + ", ".join(f"0x{b:02X}" for b in chunk) + ",")
    return "\n".join(lines)


def emit_font_rs(name: str, line_h: int, baseline: int, digit_adv: int, glyphs: list[GlyphData], blob: bytes) -> str:
    g_lines = []
    for g in glyphs:
        label = chr(g.ch)
        if label == "\\":
            label = "backslash"
        elif label == "'":
            label = "apos"
        g_lines.append(
            f"    AaGlyph {{ offset: {g.data_off}, width: {g.width}, height: {g.height}, "
            f"x_off: {g.x_off}, y_off: {g.y_off}, advance: {g.advance} }}, // '{label}'"
        )
    return f"""static {name}_DATA: [u8; {len(blob)}] = [
{fmt_byte_array(blob)}
];

static {name}_GLYPHS: [AaGlyph; {NUM_CH}] = [
{chr(10).join(g_lines)}
];

pub static {name}: AaFont = AaFont {{
    line_height: {line_h},
    baseline: {baseline},
    digit_advance: {digit_adv},
    glyphs: &{name}_GLYPHS,
    data: &{name}_DATA,
}};
"""


def main() -> int:
    ft = load_freetype()
    lib = ctypes.c_void_p()
    err = ft.FT_Init_FreeType(ctypes.byref(lib))
    if err != 0:
        raise RuntimeError(f"FT_Init_FreeType failed ({err})")
    try:
        specs = [
            # (const_name, ttf_file, pt_26_6, line_h, baseline, tracking, gamma)
            ("FONT_AA_SMALL", FONTS_DIR / "Inter-Medium.ttf", int(round(9.5 * 64)), 11, 8, 0, 0.85),
            ("FONT_AA_MEDIUM", FONTS_DIR / "Inter-SemiBold.ttf", int(round(13.0 * 64)), 15, 11, 0, 0.90),
            ("FONT_AA_LARGE", FONTS_DIR / "Inter-SemiBold.ttf", int(round(19.0 * 64)), 21, 16, 0, 0.92),
        ]
        sections = []
        total_bytes = 0
        for name, ttf, sz, lh, bl, tr, gm in specs:
            if not ttf.exists():
                raise FileNotFoundError(ttf)
            glyphs, blob, dadv = rasterize_font(ft, lib, ttf, sz, lh, bl, tr, gm)
            total_bytes += len(blob) + NUM_CH * 8
            print(f"{name}: line_h={lh}, baseline={bl}, digit_adv={dadv}, blob={len(blob)} B, total~{len(blob) + NUM_CH * 8} B")
            sections.append(emit_font_rs(name, lh, bl, dadv, glyphs, blob))
        print(f"Total flash .rodata ~ {total_bytes} B ({total_bytes / 1024.0:.1f} KiB)")

        out = """// SPDX-License-Identifier: GPL-3.0-only
// Generated by `scripts/gen_lcd_fonts.py` from official SIL OFL 1.1 Inter TTFs (`assets/fonts/`).
// 4-bit grayscale alpha proportional fonts with fixed tabular digit advance (`0..=9`).
// Stored strictly in flash `.rodata` (0 B DTCM, 0 B OCRAM, 0 B ITCM).

pub const AA_FONT_FIRST_CHAR: u8 = 0x20;
pub const AA_FONT_LAST_CHAR: u8 = 0x7E;

#[derive(Clone, Copy)]
pub struct AaGlyph {
    pub offset: u16,
    pub width: u8,
    pub height: u8,
    pub x_off: i8,
    pub y_off: u8,
    pub advance: u8,
}

#[derive(Clone, Copy)]
pub struct AaFont {
    pub line_height: u8,
    pub baseline: u8,
    pub digit_advance: u8,
    pub glyphs: &'static [AaGlyph; 95],
    pub data: &'static [u8],
}

impl AaFont {
    #[inline]
    pub fn glyph(&self, ch: u8) -> &'static AaGlyph {
        let idx = if (AA_FONT_FIRST_CHAR..=AA_FONT_LAST_CHAR).contains(&ch) {
            (ch - AA_FONT_FIRST_CHAR) as usize
        } else {
            0
        };
        &self.glyphs[idx]
    }

    #[inline]
    pub fn measure_width(&self, bytes: &[u8]) -> u16 {
        let mut w = 0u16;
        for &b in bytes {
            w = w.saturating_add(self.glyph(b).advance as u16);
        }
        w
    }

    #[inline]
    pub fn alpha_at(&self, g: &AaGlyph, gx: usize, gy: usize) -> u8 {
        let px_idx = gy * (g.width as usize) + gx;
        let byte = self.data[(g.offset as usize) + (px_idx >> 1)];
        let nib = if (px_idx & 1) == 0 { byte >> 4 } else { byte & 0x0F };
        // Expand 4-bit `0..=15` -> 8-bit `0..=255` (`nib * 17`).
        nib * 17
    }
}

"""
        out += "\n".join(sections)
        OUT_RS.write_text(out, encoding="utf-8")
        print(f"Wrote {OUT_RS}")
        return 0
    finally:
        ft.FT_Done_FreeType(lib)


if __name__ == "__main__":
    sys.exit(main())
