// SPDX-License-Identifier: GPL-3.0-only
// OpenGP150-Core — Shared no_std 320x240 RGB565 LCD UI renderer used by both bare-metal
// ST7789V firmware (`opengp150-fw`) and the Desktop GP-150 Hardware Emulator (`--emulator`).

pub const LCD_WIDTH: u16 = 320;
pub const LCD_HEIGHT: u16 = 240;

/// Hardware-agnostic 320x240 RGB565 display sink.
pub trait LcdSink {
    fn fill_solid(&mut self, x0: u16, y0: u16, x1: u16, y1: u16, color: u16);
    fn draw_char(&mut self, x: u16, y: u16, ch: u8, fg: u16, bg: u16, scale: u8) {
        let s = scale.max(1) as u16;
        let cell_w = 6 * s;
        let cell_h = 7 * s;
        if x + cell_w > LCD_WIDTH || y + cell_h > LCD_HEIGHT {
            return;
        }
        let idx = if (0x20..=0x7E).contains(&ch) {
            (ch - 0x20) as usize
        } else {
            0
        };
        let glyph = &FONT_5X7[idx];
        for row in 0..7u16 {
            for col in 0..6u16 {
                let on = col < 5 && ((glyph[col as usize] >> row) & 1) != 0;
                let pix = if on { fg } else { bg };
                let px = x + col * s;
                let py = y + row * s;
                self.fill_solid(px, py, px + s - 1, py + s - 1, pix);
            }
        }
    }
    fn draw_icon_16x12(&mut self, x: u16, y: u16, icon: &[u16; 12], fg: u16, bg: u16) {
        if x + 16 > LCD_WIDTH || y + 12 > LCD_HEIGHT {
            return;
        }
        for (row_i, &row) in icon.iter().enumerate() {
            let py = y + row_i as u16;
            for col in 0..16u16 {
                let on = ((row >> (15 - col)) & 1) != 0;
                let px = x + col;
                self.fill_solid(px, py, px, py, if on { fg } else { bg });
            }
        }
    }
}

pub const fn rgb565(r: u8, g: u8, b: u8) -> u16 {
    (((r as u16) & 0xF8) << 8) | (((g as u16) & 0xFC) << 3) | ((b as u16) >> 3)
}

/// Bounds-checked rectangle fill (`w`x`h` pixels at `(x, y)`).

#[rustfmt::skip]
static FONT_5X7: [[u8; 5]; 95] = [
    [0x00, 0x00, 0x00, 0x00, 0x00], // ' '
    [0x00, 0x00, 0x5F, 0x00, 0x00], // '!'
    [0x00, 0x07, 0x00, 0x07, 0x00], // '"'
    [0x14, 0x7F, 0x14, 0x7F, 0x14], // '#'
    [0x24, 0x2A, 0x7F, 0x2A, 0x12], // '$'
    [0x23, 0x13, 0x08, 0x64, 0x62], // '%'
    [0x36, 0x49, 0x55, 0x22, 0x50], // '&'
    [0x00, 0x05, 0x03, 0x00, 0x00], // '\''
    [0x00, 0x1C, 0x22, 0x41, 0x00], // '('
    [0x00, 0x41, 0x22, 0x1C, 0x00], // ')'
    [0x14, 0x08, 0x3E, 0x08, 0x14], // '*'
    [0x08, 0x08, 0x3E, 0x08, 0x08], // '+'
    [0x00, 0x50, 0x30, 0x00, 0x00], // ','
    [0x08, 0x08, 0x08, 0x08, 0x08], // '-'
    [0x00, 0x60, 0x60, 0x00, 0x00], // '.'
    [0x20, 0x10, 0x08, 0x04, 0x02], // '/'
    [0x3E, 0x51, 0x49, 0x45, 0x3E], // '0'
    [0x00, 0x42, 0x7F, 0x40, 0x00], // '1'
    [0x42, 0x61, 0x51, 0x49, 0x46], // '2'
    [0x21, 0x41, 0x45, 0x4B, 0x31], // '3'
    [0x18, 0x14, 0x12, 0x7F, 0x10], // '4'
    [0x27, 0x45, 0x45, 0x45, 0x39], // '5'
    [0x3C, 0x4A, 0x49, 0x49, 0x30], // '6'
    [0x01, 0x71, 0x09, 0x05, 0x03], // '7'
    [0x36, 0x49, 0x49, 0x49, 0x36], // '8'
    [0x06, 0x49, 0x49, 0x29, 0x1E], // '9'
    [0x00, 0x36, 0x36, 0x00, 0x00], // ':'
    [0x00, 0x56, 0x36, 0x00, 0x00], // ';'
    [0x08, 0x14, 0x22, 0x41, 0x00], // '<'
    [0x14, 0x14, 0x14, 0x14, 0x14], // '='
    [0x00, 0x41, 0x22, 0x14, 0x08], // '>'
    [0x02, 0x01, 0x51, 0x09, 0x06], // '?'
    [0x32, 0x49, 0x79, 0x41, 0x3E], // '@'
    [0x7E, 0x11, 0x11, 0x11, 0x7E], // 'A'
    [0x7F, 0x49, 0x49, 0x49, 0x36], // 'B'
    [0x3E, 0x41, 0x41, 0x41, 0x22], // 'C'
    [0x7F, 0x41, 0x41, 0x22, 0x1C], // 'D'
    [0x7F, 0x49, 0x49, 0x49, 0x41], // 'E'
    [0x7F, 0x09, 0x09, 0x09, 0x01], // 'F'
    [0x3E, 0x41, 0x49, 0x49, 0x7A], // 'G'
    [0x7F, 0x08, 0x08, 0x08, 0x7F], // 'H'
    [0x00, 0x41, 0x7F, 0x41, 0x00], // 'I'
    [0x20, 0x40, 0x41, 0x3F, 0x01], // 'J'
    [0x7F, 0x08, 0x14, 0x22, 0x41], // 'K'
    [0x7F, 0x40, 0x40, 0x40, 0x40], // 'L'
    [0x7F, 0x02, 0x0C, 0x02, 0x7F], // 'M'
    [0x7F, 0x04, 0x08, 0x10, 0x7F], // 'N'
    [0x3E, 0x41, 0x41, 0x41, 0x3E], // 'O'
    [0x7F, 0x09, 0x09, 0x09, 0x06], // 'P'
    [0x3E, 0x41, 0x51, 0x21, 0x5E], // 'Q'
    [0x7F, 0x09, 0x19, 0x29, 0x46], // 'R'
    [0x46, 0x49, 0x49, 0x49, 0x31], // 'S'
    [0x01, 0x01, 0x7F, 0x01, 0x01], // 'T'
    [0x3F, 0x40, 0x40, 0x40, 0x3F], // 'U'
    [0x1F, 0x20, 0x40, 0x20, 0x1F], // 'V'
    [0x3F, 0x40, 0x38, 0x40, 0x3F], // 'W'
    [0x63, 0x14, 0x08, 0x14, 0x63], // 'X'
    [0x07, 0x08, 0x70, 0x08, 0x07], // 'Y'
    [0x61, 0x51, 0x49, 0x45, 0x43], // 'Z'
    [0x00, 0x7F, 0x41, 0x41, 0x00], // '['
    [0x02, 0x04, 0x08, 0x10, 0x20], // '\\'
    [0x00, 0x41, 0x41, 0x7F, 0x00], // ']'
    [0x04, 0x02, 0x01, 0x02, 0x04], // '^'
    [0x40, 0x40, 0x40, 0x40, 0x40], // '_'
    [0x00, 0x01, 0x02, 0x04, 0x00], // '`'
    [0x20, 0x54, 0x54, 0x54, 0x78], // 'a'
    [0x7F, 0x48, 0x44, 0x44, 0x38], // 'b'
    [0x38, 0x44, 0x44, 0x44, 0x20], // 'c'
    [0x38, 0x44, 0x44, 0x48, 0x7F], // 'd'
    [0x38, 0x54, 0x54, 0x54, 0x18], // 'e'
    [0x08, 0x7E, 0x09, 0x01, 0x02], // 'f'
    [0x0C, 0x52, 0x52, 0x52, 0x3E], // 'g'
    [0x7F, 0x08, 0x04, 0x04, 0x78], // 'h'
    [0x00, 0x44, 0x7D, 0x40, 0x00], // 'i'
    [0x20, 0x40, 0x44, 0x3D, 0x00], // 'j'
    [0x7F, 0x10, 0x28, 0x44, 0x00], // 'k'
    [0x00, 0x41, 0x7F, 0x40, 0x00], // 'l'
    [0x7C, 0x04, 0x18, 0x04, 0x78], // 'm'
    [0x7C, 0x08, 0x04, 0x04, 0x78], // 'n'
    [0x38, 0x44, 0x44, 0x44, 0x38], // 'o'
    [0x7C, 0x14, 0x14, 0x14, 0x08], // 'p'
    [0x08, 0x14, 0x14, 0x18, 0x7C], // 'q'
    [0x7C, 0x08, 0x04, 0x04, 0x08], // 'r'
    [0x48, 0x54, 0x54, 0x54, 0x20], // 's'
    [0x04, 0x3F, 0x44, 0x40, 0x20], // 't'
    [0x3C, 0x40, 0x40, 0x20, 0x7C], // 'u'
    [0x1C, 0x20, 0x40, 0x20, 0x1C], // 'v'
    [0x3C, 0x40, 0x30, 0x40, 0x3C], // 'w'
    [0x44, 0x28, 0x10, 0x28, 0x44], // 'x'
    [0x0C, 0x50, 0x50, 0x50, 0x3C], // 'y'
    [0x44, 0x64, 0x54, 0x4C, 0x44], // 'z'
    [0x00, 0x08, 0x36, 0x41, 0x00], // '{'
    [0x00, 0x00, 0x7F, 0x00, 0x00], // '|'
    [0x00, 0x41, 0x36, 0x08, 0x00], // '}'
    [0x08, 0x04, 0x08, 0x10, 0x08], // '~'
];

/// Renders a single ASCII glyph at `(x, y)` in a `(6*scale) x (7*scale)` cell.


#[inline]
fn lcd_draw_rect<S: LcdSink>(sink: &mut S, x: u16, y: u16, w: u16, h: u16, color: u16) {
    if w == 0 || h == 0 || x >= LCD_WIDTH || y >= LCD_HEIGHT {
        return;
    }
    let x1 = x.saturating_add(w - 1).min(LCD_WIDTH - 1);
    let y1 = y.saturating_add(h - 1).min(LCD_HEIGHT - 1);
    sink.fill_solid(x, y, x1, y1, color);
}

#[inline]
fn lcd_draw_bytes<S: LcdSink>(sink: &mut S, mut x: u16, y: u16, bytes: &[u8], fg: u16, bg: u16, scale: u8) {
    let step = 6 * scale.max(1) as u16;
    for &b in bytes {
        if x + step > LCD_WIDTH {
            break;
        }
        sink.draw_char(x, y, b, fg, bg, scale);
        x += step;
    }
}

/// Active on-device LCD page.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum UiPage {
    Home,
    BlockParams,
    EditChain,
    GlobalMenu,
    GlobalEqMenu,
    ExpMenu,
    StompGig,
    Looper,
    DrumMenu,
    HelpGuide,
    SavePrompt,
    SetlistDeck,
    AutoTrimWizard,
}

pub const GLOBAL_MENU_ITEMS: usize = 32;
pub const GLOBAL_CATEGORY_COUNT: usize = 6;
pub const GLOBAL_EQ_MENU_ITEMS: usize = 18;
pub const EXP_MENU_ITEMS: usize = 15;
pub const DRUM_MENU_ITEMS: usize = 6;
pub const HELP_GUIDE_PAGES: u8 = 5;

/// Canonical 6-category partition of all 32 `GLOBAL_MENU_ITEMS` indices (`0..32`).
pub const GLOBAL_CAT_AUDIO: &[u8] = &[1, 23, 2, 3, 14, 29, 30, 31, 4, 5, 6, 12];
pub const GLOBAL_CAT_CALIB: &[u8] = &[0, 27];
pub const GLOBAL_CAT_MIDI_EXP: &[u8] = &[9, 10, 11, 19, 20, 13, 18];
pub const GLOBAL_CAT_ENGINE: &[u8] = &[16, 22, 21];
pub const GLOBAL_CAT_LOOPER: &[u8] = &[24];
pub const GLOBAL_CAT_SYSTEM: &[u8] = &[17, 7, 8, 15, 25, 26, 28];

pub const fn global_category_items(cat: u8) -> &'static [u8] {
    match cat {
        0 => GLOBAL_CAT_AUDIO,
        1 => GLOBAL_CAT_CALIB,
        2 => GLOBAL_CAT_MIDI_EXP,
        3 => GLOBAL_CAT_ENGINE,
        4 => GLOBAL_CAT_LOOPER,
        5 => GLOBAL_CAT_SYSTEM,
        _ => GLOBAL_CAT_AUDIO,
    }
}

/// Resolves a category sub-page row cursor into the underlying `GLOBAL_MENU_ITEMS` index (`0..29`).
pub fn global_subpage_item_idx(cat: u8, cursor: u8) -> usize {
    let items = global_category_items(cat);
    let idx = (cursor as usize).min(items.len().saturating_sub(1));
    items[idx] as usize
}

/// Returns the first visible item index (matching the `y = 60..213` divided sub-page layout)
/// so hardware knobs K1..K3 always track visible rows.
pub fn global_subpage_item_scroll(cat: u8, cursor: usize) -> usize {
    let items = global_category_items(cat);
    if items.is_empty() {
        return 0;
    }
    let cur = cursor.min(items.len() - 1);
    let mut rows: [(u8, bool); 16] = [(0, false); 16];
    let (row_len, cur_row) = build_global_subpage_rows(cat, cur, &mut rows);
    let top_row = compute_global_subpage_top_row(&rows[..row_len], cur_row);
    for &(val, is_hdr) in &rows[top_row..row_len] {
        if !is_hdr {
            return val as usize;
        }
    }
    0
}

const GLOBAL_TILE_LABELS: [&[u8]; GLOBAL_CATEGORY_COUNT] = [
    b"AUDIO",
    b"CALIB",
    b"MIDI/EXP",
    b"ENGINE",
    b"LOOPER",
    b"SYSTEM",
];

const GLOBAL_TILE_ACCENTS: [u16; GLOBAL_CATEGORY_COUNT] = [
    rgb565(41, 182, 246),  // AUDIO    #29B6F6 Cyan
    rgb565(232, 197, 71),  // CALIB    #E8C547 Amber
    rgb565(38, 166, 154),  // MIDI/EXP #26A69A Teal
    rgb565(245, 130, 32),  // ENGINE   #F58220 Orange
    rgb565(67, 209, 88),   // LOOPER   #43D158 Green
    rgb565(170, 180, 198), // SYSTEM   #AAB4C6 Slate
];

/// Strictly `const` 16x12 pixel-art icons stored in flash `.rodata` (rendered at 2x = 32x24).
const GLOBAL_TILE_ICONS: [[u16; 12]; GLOBAL_CATEGORY_COUNT] = [
    // 0: AUDIO (speaker cone + waves)
    [
        0b0000_0010_0000_0000,
        0b0000_0110_0000_0100,
        0b0000_1110_0010_0010,
        0b0111_1110_0001_0001,
        0b0111_1110_0001_0001,
        0b0111_1110_0001_0001,
        0b0111_1110_0001_0001,
        0b0111_1110_0001_0001,
        0b0000_1110_0010_0010,
        0b0000_0110_0000_0100,
        0b0000_0010_0000_0000,
        0b0000_0000_0000_0000,
    ],
    // 1: CALIB (precision crosshair gauge)
    [
        0b0000_0001_1000_0000,
        0b0000_0111_1110_0000,
        0b0000_1101_1011_0000,
        0b0001_1000_0001_1000,
        0b0011_0001_1000_1100,
        0b0111_1011_1101_1110,
        0b0011_0001_1000_1100,
        0b0001_1000_0001_1000,
        0b0000_1101_1011_0000,
        0b0000_0111_1110_0000,
        0b0000_0001_1000_0000,
        0b0000_0000_0000_0000,
    ],
    // 2: MIDI/EXP (5-pin DIN socket)
    [
        0b0000_0111_1110_0000,
        0b0001_1000_0001_1000,
        0b0010_0001_1000_0100,
        0b0100_0001_1000_0010,
        0b0100_1100_0011_0010,
        0b0100_1100_0011_0010,
        0b0100_0000_0000_0010,
        0b0101_1000_0001_1010,
        0b0010_0011_1100_0100,
        0b0001_1000_0001_1000,
        0b0000_0111_1110_0000,
        0b0000_0000_0000_0000,
    ],
    // 3: ENGINE (IC processor with pins)
    [
        0b0000_1010_0101_0000,
        0b0000_1010_0101_0000,
        0b0011_1111_1111_1100,
        0b0010_0000_0000_0100,
        0b1110_0111_1110_0111,
        0b0010_0111_1110_0100,
        0b1110_0111_1110_0111,
        0b0010_0000_0000_0100,
        0b0011_1111_1111_1100,
        0b0000_1010_0101_0000,
        0b0000_1010_0101_0000,
        0b0000_0000_0000_0000,
    ],
    // 4: LOOPER (circular loop arrows)
    [
        0b0000_0111_1100_0000,
        0b0001_1000_0011_0000,
        0b0010_0000_0001_1000,
        0b0100_0000_0111_1100,
        0b0100_0000_0001_1000,
        0b0000_0000_0000_0010,
        0b0000_0000_0000_0010,
        0b0001_1000_0000_0010,
        0b0011_1110_0000_0010,
        0b0001_1000_0000_0100,
        0b0000_1100_0001_1000,
        0b0000_0011_1110_0000,
    ],
    // 5: SYSTEM (settings gear)
    [
        0b0000_0110_0110_0000,
        0b0001_1111_1111_1000,
        0b0011_1000_0001_1100,
        0b0111_0011_1100_1110,
        0b0110_0110_0110_0110,
        0b1110_0110_0110_0111,
        0b1110_0110_0110_0111,
        0b0110_0110_0110_0110,
        0b0111_0011_1100_1110,
        0b0011_1000_0001_1100,
        0b0001_1111_1111_1000,
        0b0000_0110_0110_0000,
    ],
];

const GLOBAL_SUB_HEADERS: [&[u8]; 11] = [
    b"OUTPUTS",                 // 0
    b"USB AUDIO",               // 1
    b"MASTER EQ",               // 2
    b"INPUT GAIN & CAL",        // 3
    b"MIDI ROUTING",            // 4
    b"PEDAL & SWITCH",          // 5
    b"PERFORMANCE & WORKFLOW",  // 6
    b"PHRASE LOOPER",           // 7
    b"DISPLAY & WIRELESS",      // 8
    b"POWER",                   // 9
    b"DEVICE & FIRMWARE",       // 10
];

fn build_global_subpage_rows(cat: u8, cur_item_pos: usize, out: &mut [(u8, bool); 16]) -> (usize, usize) {
    let mut len = 0usize;
    let mut cur_row = 0usize;
    let mut push = |val: u8, is_hdr: bool| {
        if len < out.len() {
            if !is_hdr && val as usize == cur_item_pos {
                cur_row = len;
            }
            out[len] = (val, is_hdr);
            len += 1;
        }
    };
    match cat {
        0 => {
            // AUDIO: 1, 23, 2, 3, 14, 29, 30, 31 | 4, 5, 6 | 12
            push(0, true);
            for p in 0..8 { push(p, false); }
            push(1, true);
            for p in 8..11 { push(p, false); }
            push(2, true);
            push(11, false);
        }
        1 => {
            // CALIB: 0, 27
            push(3, true);
            push(0, false);
            push(1, false);
        }
        2 => {
            // MIDI/EXP: 9, 10, 11, 19, 20 | 13, 18
            push(4, true);
            for p in 0..5 { push(p, false); }
            push(5, true);
            push(5, false);
            push(6, false);
        }
        3 => {
            // ENGINE: 16, 22, 21
            push(6, true);
            push(0, false);
            push(1, false);
            push(2, false);
        }
        4 => {
            // LOOPER: 24
            push(7, true);
            push(0, false);
        }
        _ => {
            // SYSTEM: 17, 7, 8 | 15 | 25, 26, 28
            push(8, true);
            for p in 0..3 { push(p, false); }
            push(9, true);
            push(3, false);
            push(10, true);
            for p in 4..7 { push(p, false); }
        }
    }
    (len, cur_row)
}

const GLOBAL_LIST_BUDGET_PX: u16 = 154; // y = 60..213

fn global_row_pitch(is_hdr: bool) -> u16 {
    if is_hdr { 14 } else { 28 }
}

fn compute_global_subpage_top_row(rows: &[(u8, bool)], cur_row: usize) -> usize {
    if rows.is_empty() {
        return 0;
    }
    let target = cur_row.min(rows.len() - 1);
    let mut top = 0usize;
    loop {
        let mut h = 0u16;
        let mut fits = false;
        for (i, &(_, is_hdr)) in rows.iter().enumerate().skip(top) {
            let p = global_row_pitch(is_hdr);
            if h + p > GLOBAL_LIST_BUDGET_PX {
                break;
            }
            h += p;
            if i == target {
                fits = true;
                break;
            }
        }
        if fits || top >= target {
            break;
        }
        top += 1;
    }
    top
}

#[allow(unused_unsafe)]
fn draw_icon_16x12_2x<S: LcdSink>(sink: &mut S, x: u16, y: u16, icon: &[u16; 12], fg: u16) {
    for (ry, &row) in icon.iter().enumerate() {
        let py = y + (ry as u16) * 2;
        for col in 0..16u16 {
            if ((row >> (15 - col)) & 1) != 0 {
                let px = x + col * 2;
                unsafe { lcd_draw_rect(sink, px, py, 2, 2, fg) };
            }
        }
    }
}

/// Snapshot passed to the ST7789V status UI renderer.
pub struct LcdUiState<'a> {
    pub slot: u16,
    pub preset_name: &'a [u8],
    pub active_mask: u16,
    pub empty_mask: u16,
    pub amp_mix_mask: u16,
    pub amp_mix_active: bool,
    pub order: &'a [u8; 12],
    pub block_categories: &'a [u8; 12],
    pub block_routes: &'a [u8; 12],
    pub sample_rate: u32,
    pub usb_configured: bool,
    pub cpu_pct: u8,
    pub dsp_warn: u8, // 0=ok, 1=amber (high CPU), 2=red (critical CPU/overrun)
    pub tuner_enabled: bool,
    pub tuner_mode: u8,
    pub tuner_midi_note: u8,
    pub tuner_octave: i8,
    pub tuner_cents: i8,
    pub drum_enabled: bool,
    pub drum_bpm: u8,
    pub drum_style: u8,
    pub drum_subdivision: u8,
    pub drum_volume: u8,
    pub drum_sync: bool,
    pub drum_cursor: u8,
    pub bootloader_mode: bool,
    pub page: UiPage,
    pub selected_block: u8,
    pub selected_effect_id: u32,
    pub selected_model_label: &'a [u8; 24],
    pub block_params: &'a [f32; crate::MAX_SLOT_PARAMS],
    pub param_cursor: u8,
    pub param_scroll: u8,
    pub param_editing: bool,
    pub global: &'a crate::GlobalSettings,
    pub usb_loop_status: u8,
    pub usb_loop_diag: (u32, u32),
    pub ext_host: crate::ext_host::HostView,
    pub ext_host_cursor: u8,
    pub global_subpage: Option<u8>,
    pub global_cursor: u8,
    pub global_eq_cursor: u8,
    pub exp_cursor: u8,
    pub exp_pct: u8,
    pub exp_raw: u16,
    pub exp2_pct: u8,
    pub exp2_raw: u16,
    pub exp_cal_step: u8,
    pub exp_cal_target: u8,
    pub exp_draft_dirty: bool,
    pub save_banner: bool,
    pub bt_active: bool,
    pub save_name: &'a [u8; 16],
    pub save_cursor: u8,
    pub meter_level: u8,
    pub meter_clip: bool,
    pub preset_dirty: bool,
    /// Active dynamics Gain Reduction in tenths of dB (`0..=300` = `0.0..=-30.0 dB`).
    pub gr_db_x10: u16,
    pub battery_pct: u8,
    pub battery_charging: bool,
    pub stomp_active_mask: u16,
    pub midi_learn_active: bool,
    pub clock_bpm: u16,
    pub midi_cfg: &'a crate::midi::PresetMidiConfig,
    /// Active OTA firmware update progress (`0..=100`, where `100` means verified & rebooting).
    pub ota_pct: Option<u8>,
    pub active_scene: u8,
    pub looper: crate::looper::LooperStatus,
    pub cpu_guard_banner: bool,
    pub stomp_help_open: bool,
    pub help_page: u8,
    pub mode_toast: Option<&'a [u8]>,
    pub tap_tempo_active: bool,
    pub tap_blink_on: bool,
    pub exp1_b_active: bool,
    pub setlist_name: &'a [u8],
    pub setlist_song_idx: u8,
    pub setlist_song_count: u8,
    pub setlist_now_name: &'a [u8],
    pub setlist_next_name: &'a [u8],
    pub setlist_preset_idx: u16,
    pub setlist_scene_idx: u8,
    pub auto_trim_rem_ms: u16,
    pub auto_trim_peak: f32,
    pub auto_trim_live_peak: f32,
    pub auto_trim_rec_db: i8,
    pub factory_reset_arm: bool,
}

/// Dims an RGB565 color to ~37% brightness for bypassed block styling.
pub const fn dim_rgb565(c: u16) -> u16 {
    let r = (((c >> 11) & 0x1F) * 3) >> 3;
    let g = (((c >> 5) & 0x3F) * 3) >> 3;
    let b = ((c & 0x1F) * 3) >> 3;
    (r << 11) | (g << 5) | b
}

/// Flash-resident 16x12 1-bit monochrome vector glyphs (`0..12` = PRE..MIX, `13` = USB loop, `14` = Empty).
#[rustfmt::skip]
const BLOCK_ICONS_16X12: [[u16; 12]; crate::CATEGORY_COUNT + 1] = [
    // 0: PRE / Comp (compression knee + threshold floor)
    [0x000C, 0x001C, 0x0030, 0x0060, 0x00C0, 0x0380, 0x0400, 0x0800, 0x1000, 0x2000, 0x4000, 0x7FFE],
    // 1: WAH (resonant rocker curve)
    [0x07E0, 0x0FF0, 0x1818, 0x300C, 0x300C, 0x6006, 0x6006, 0x0000, 0x7FFE, 0x7FFE, 0x3FFC, 0x1FF8],
    // 2: DST / Drive (stomp pedal + clipped square wave)
    [0x3FFC, 0x4002, 0x40F2, 0x4092, 0x4E92, 0x489E, 0x4002, 0x4002, 0x4182, 0x4182, 0x4002, 0x3FFC],
    // 3: NAM (neural amp head + core node)
    [0x7FFE, 0x8001, 0x9999, 0x8001, 0xFFFF, 0x8181, 0x83C1, 0x87E1, 0x83C1, 0x8181, 0x8001, 0x7FFE],
    // 4: AMP (tube amp head + knobs + grille)
    [0x7FFE, 0x8001, 0xAD55, 0x8001, 0xFFFF, 0x8001, 0xBFFD, 0x8001, 0xBFFD, 0x8001, 0xBFFD, 0x7FFE],
    // 5: NR / Gate (steep downward gate knee)
    [0x0000, 0x003E, 0x0040, 0x0080, 0x0300, 0x0400, 0x0800, 0x1000, 0x7E00, 0x0000, 0x7FFE, 0x0000],
    // 6: CAB / IR (speaker cab + concentric cone)
    [0x7FFE, 0x8001, 0x83C1, 0x8421, 0x8991, 0x8991, 0x8991, 0x8421, 0x83C1, 0x8001, 0x4002, 0x7FFE],
    // 7: EQ (3 vertical fader sliders)
    [0x2108, 0x7108, 0x211C, 0x2108, 0x2388, 0x2108, 0x2108, 0x211C, 0x7108, 0x2108, 0x2108, 0x2108],
    // 8: MOD (sine wave)
    [0x0000, 0x0E00, 0x1100, 0x2080, 0x2080, 0x4040, 0x8020, 0x0021, 0x0012, 0x000C, 0x0000, 0x0000],
    // 9: DLY (overlapping echo circles)
    [0x0000, 0x3C00, 0x4200, 0x81C0, 0x8220, 0x8418, 0x8424, 0x4224, 0x3C18, 0x0000, 0x0000, 0x0000],
    // 10: RVB (3D wireframe room cube)
    [0x0FF8, 0x1808, 0x2808, 0x7FF8, 0x4810, 0x4820, 0x4FE0, 0x4420, 0x4220, 0x7FE0, 0x0000, 0x0000],
    // 11: VOL (ascending volume wedge)
    [0x0000, 0x0006, 0x001E, 0x007E, 0x01FE, 0x07FE, 0x1FFE, 0x7FFE, 0x0000, 0x7FFE, 0x0000, 0x0000],
    // 12: AMP MIX (dual parallel split/rejoin)
    [0x0000, 0x07E0, 0x0810, 0x1008, 0xE007, 0x0000, 0xE007, 0x1008, 0x0810, 0x07E0, 0x0000, 0x0000],
    // 13: USB send/return
    [0x0000, 0x0080, 0x0040, 0x7FE0, 0x0040, 0x0080, 0x0100, 0x0200, 0x07FE, 0x0200, 0x0100, 0x0000],
    // 14: EMPTY (+ subtle crosshair)
    [0x0000, 0x0000, 0x0000, 0x0180, 0x0180, 0x07E0, 0x07E0, 0x0180, 0x0180, 0x0000, 0x0000, 0x0000],
];

fn lcd_draw_icon_16x12<S: LcdSink>(sink: &mut S, x: u16, y: u16, icon: &[u16; 12], fg: u16, bg: u16) {
    sink.draw_icon_16x12(x, y, icon, fg, bg);
}

fn format_u16_pad(val: u16, buf: &mut [u8], digits: usize) {
    let mut v = val;
    for i in (0..digits).rev() {
        buf[i] = b'0' + (v % 10) as u8;
        v /= 10;
    }
}

fn format_i32_right(val: i32, buf: &mut [u8]) {
    buf.fill(b' ');
    let neg = val < 0;
    let mut v = val.unsigned_abs();
    let mut pos = buf.len();
    loop {
        if pos == 0 {
            break;
        }
        pos -= 1;
        buf[pos] = b'0' + (v % 10) as u8;
        v /= 10;
        if v == 0 {
            break;
        }
    }
    if neg && pos > 0 {
        buf[pos - 1] = b'-';
    }
}

fn copy_label(dst: &mut [u8], src: &[u8]) {
    dst.fill(b' ');
    let n = dst.len().min(src.len());
    dst[..n].copy_from_slice(&src[..n]);
}

#[allow(unused_unsafe)]
fn draw_box_outline<S: LcdSink>(sink: &mut S, x: u16, y: u16, w: u16, h: u16, t: u16, col: u16) {
    unsafe {
        lcd_draw_rect(sink, x, y, w, t, col);
        lcd_draw_rect(sink, x, y + h - t, w, t, col);
        lcd_draw_rect(sink, x, y, t, h, col);
        lcd_draw_rect(sink, x + w - t, y, t, h, col);
    }
}

#[allow(unused_unsafe)]
fn draw_h_bar<S: LcdSink>(sink: &mut S, x: u16, y: u16, w: u16, h: u16, fill_w: u16, fill_col: u16, empty_col: u16) {
    let fw = fill_w.min(w);
    unsafe {
        if fw > 0 {
            lcd_draw_rect(sink, x, y, fw, h, fill_col);
        }
        if fw < w {
            lcd_draw_rect(sink, x + fw, y, w - fw, h, empty_col);
        }
    }
}

/// Draws the live stereo audio meter bar (`x = 12..146`) and CLIP/LIVE badge inside the Home bottom deck.
#[allow(clippy::too_many_arguments)]
#[allow(unused_unsafe)]
fn draw_audio_meter_bar<S: LcdSink>(
    sink: &mut S,
    level: u8,
    clip: bool,
    draw_badge: bool,
    green: u16,
    amber: u16,
    red: u16,
    dim_pill: u16,
    card_bg: u16,
    white: u16,
    muted: u16,
) {
    // Track span: x = 12..146 (134 px): 0..94 green, 94..122 amber, 122..134 red.
    let fill = ((level.min(100) as u16) * 134) / 100;
    let fill_green = fill.min(94);
    let fill_amber = fill.saturating_sub(94).min(28);
    let fill_red = if clip { 12 } else { fill.saturating_sub(122).min(12) };
    unsafe {
        draw_h_bar(sink, 12, 178, 94, 5, fill_green, green, dim_pill);
        draw_h_bar(sink, 106, 178, 28, 5, fill_amber, amber, dim_pill);
        draw_h_bar(sink, 134, 178, 12, 5, fill_red, red, dim_pill);
        if draw_badge {
            if clip {
                lcd_draw_rect(sink, 152, 175, 36, 11, red);
                lcd_draw_bytes(sink, 158, 177, b"CLIP", white, red, 1);
            } else {
                lcd_draw_rect(sink, 152, 175, 36, 11, card_bg);
                lcd_draw_bytes(sink, 156, 177, b"LIVE", muted, card_bg, 1);
            }
        }
    }
}

#[derive(Clone, Copy)]
struct CachedUiState {
    slot: u16,
    preset_name: [u8; 13],
    active_mask: u16,
    empty_mask: u16,
    amp_mix_mask: u16,
    amp_mix_active: bool,
    order: [u8; 12],
    block_categories: [u8; 12],
    block_routes: [u8; 12],
    usb_configured: bool,
    cpu_pct: u8,
    dsp_warn: u8,
    tuner_enabled: bool,
    tuner_mode: u8,
    tuner_midi_note: u8,
    tuner_octave: i8,
    tuner_cents: i8,
    drum_enabled: bool,
    drum_bpm: u8,
    drum_style: u8,
    drum_subdivision: u8,
    drum_volume: u8,
    drum_sync: bool,
    drum_cursor: u8,
    bootloader_mode: bool,
    page: UiPage,
    selected_block: u8,
    selected_effect_id: u32,
    selected_model_label: [u8; 24],
    preview_vals: [i32; 3],
    block_params: [f32; crate::MAX_SLOT_PARAMS],
    param_cursor: u8,
    param_scroll: u8,
    param_editing: bool,
    global: crate::GlobalSettings,
    usb_loop_status: u8,
    usb_loop_diag: (u32, u32),
    ext_host: crate::ext_host::HostView,
    ext_host_cursor: u8,
    global_subpage: Option<u8>,
    global_cursor: u8,
    global_eq_cursor: u8,
    exp_cursor: u8,
    exp_pct: u8,
    exp_raw: u16,
    exp2_pct: u8,
    exp2_raw: u16,
    exp_cal_step: u8,
    exp_cal_target: u8,
    exp_draft_dirty: bool,
    save_banner: bool,
    bt_active: bool,
    save_name: [u8; 16],
    save_cursor: u8,
    meter_level: u8,
    meter_clip: bool,
    preset_dirty: bool,
    gr_db_x10: u16,
    battery_pct: u8,
    battery_charging: bool,
    stomp_active_mask: u16,
    midi_learn_active: bool,
    clock_bpm: u16,
    stomp_cfg_hash: u16,
    ota_pct: Option<u8>,
    active_scene: u8,
    looper: crate::looper::LooperStatus,
    cpu_guard_banner: bool,
    stomp_help_open: bool,
    help_page: u8,
    mode_toast_hash: u8,
    tap_tempo_active: bool,
    tap_blink_on: bool,
    exp1_b_active: bool,
    auto_trim_rem_ms: u16,
    auto_trim_peak: f32,
    auto_trim_live_peak: f32,
    auto_trim_rec_db: i8,
    factory_reset_arm: bool,
}

fn stomp_cfg_digest(cfg: &crate::midi::PresetMidiConfig) -> u16 {
    let mut raw = [0u8; crate::midi::PresetMidiConfig::WIRE_LEN];
    cfg.encode(&mut raw);
    crate::crc16_modbus(&raw)
}

/// Persistent frame diff cache (placed in `.sdram_bss` on firmware, heap/stack on emulator).
pub struct UiRenderCache {
    prev: Option<CachedUiState>,
}

impl Default for UiRenderCache {
    fn default() -> Self {
        Self::new()
    }
}

impl UiRenderCache {
    pub const fn new() -> Self {
        Self { prev: None }
    }
    pub fn invalidate(&mut self) {
        self.prev = None;
    }
}

fn extract_preset_name(src: &[u8]) -> [u8; 13] {
    let mut out = [b' '; 13];
    let n = src.len().min(13);
    for i in 0..n {
        let c = src[i];
        out[i] = if (0x20..=0x7E).contains(&c) { c } else { b' ' };
    }
    out
}

fn extract_preview_vals(
    effect_id: u32,
    cat: usize,
    params: &[f32; crate::MAX_SLOT_PARAMS],
) -> [i32; 3] {
    let descs = crate::effect_param_descs(effect_id, cat);
    let mut out = [0i32; 3];
    for k in 0..3.min(descs.len()) {
        let p_idx = descs[k].param_idx as usize;
        let val = if descs[k].unit == crate::ParamUnit::ModelIndex
            || p_idx >= crate::MAX_SLOT_PARAMS
        {
            crate::effect_model_from_id(effect_id, cat) as f32
        } else {
            params[p_idx]
        };
        out[k] = (val * 100.0) as i32;
    }
    out
}

#[inline]
fn read_desc_param_val(
    desc: &crate::BlockParamDesc,
    effect_id: u32,
    slot_or_cat: usize,
    params: &[f32; crate::MAX_SLOT_PARAMS],
) -> f32 {
    let p_idx = desc.param_idx as usize;
    if desc.unit == crate::ParamUnit::ModelIndex || p_idx >= crate::MAX_SLOT_PARAMS
    {
        crate::effect_model_from_id(effect_id, slot_or_cat) as f32
    } else {
        params[p_idx]
    }
}

fn format_param_right(
    desc: &crate::BlockParamDesc,
    val: f32,
    cat: usize,
    dst: &mut [u8],
) {
    dst.fill(b' ');
    let mut tmp = [0u8; 16];
    let n = crate::format_param_value(desc, val, cat, &mut tmp);
    let take = n.min(dst.len());
    let start = dst.len() - take;
    dst[start..].copy_from_slice(&tmp[..take]);
}

fn route_badge_3(route: u8) -> &'static [u8; 3] {
    match route {
        1 => b"L  ",
        2 => b"  R",
        _ => b"L+R",
    }
}

fn tuner_marker_x(cents: i8) -> u16 {
    let clamped = (cents as i32).clamp(-50, 50);
    (100 + 98 + (clamped * 90) / 50 - 3) as u16
}

fn global_item_eq(idx: usize, a: &crate::GlobalSettings, b: &crate::GlobalSettings) -> bool {
    match idx {
        0 => a.input_level_db == b.input_level_db,
        1 => a.output_vol == b.output_vol,
        2 => a.no_cab_left == b.no_cab_left,
        3 => a.no_cab_right == b.no_cab_right,
        4 => a.usb_mode == b.usb_mode,
        5 => a.usb_audio_vol == b.usb_audio_vol,
        6 => a.usb_rec_vol == b.usb_rec_vol,
        7 => true,
        8 => a.bt_vol == b.bt_vol,
        9 => a.midi_channel == b.midi_channel,
        10 => a.midi_in_source == b.midi_in_source,
        11 => a.midi_cc_profile == b.midi_cc_profile,
        12 => {
            a.eq_enabled == b.eq_enabled
                && a.eq_post == b.eq_post
                && a.eq_low_cut_hz == b.eq_low_cut_hz
                && a.eq_high_cut_hz == b.eq_high_cut_hz
                && a.eq_band_types == b.eq_band_types
                && a.eq_bands == b.eq_bands
        }
        13 => true,
        14 => a.hp_mode == b.hp_mode,
        15 => a.usb_charge == b.usb_charge,
        16 => a.cpu_mode == b.cpu_mode,
        17 => a.lcd_brightness == b.lcd_brightness,
        18 => a.footswitch_mode == b.footswitch_mode,
        19 => a.midi_tx_feedback == b.midi_tx_feedback,
        20 => a.midi_clock_sync == b.midi_clock_sync,
        21 => a.auto_save_preset == b.auto_save_preset,
        22 => a.fine_param_step == b.fine_param_step,
        23 => a.main_out_mode == b.main_out_mode,
        29 => a.trrs_mic_enabled == b.trrs_mic_enabled,
        30 => a.trrs_mic_vol == b.trrs_mic_vol,
        31 => a.trrs_mic_route == b.trrs_mic_route,
        _ => true,
    }
}

fn global_eq_item_eq(idx: usize, a: &crate::GlobalSettings, b: &crate::GlobalSettings) -> bool {
    match idx {
        0 => a.eq_enabled == b.eq_enabled,
        1 => a.eq_post == b.eq_post,
        2 => a.eq_low_cut_hz == b.eq_low_cut_hz,
        3 => a.eq_high_cut_hz == b.eq_high_cut_hz,
        4 => (a.eq_band_types & 1) == (b.eq_band_types & 1),
        5 => a.eq_bands[0].freq_hz == b.eq_bands[0].freq_hz,
        6 => a.eq_bands[0].gain_db10 == b.eq_bands[0].gain_db10,
        7 => a.eq_bands[0].q_x10 == b.eq_bands[0].q_x10,
        8 => a.eq_bands[1].freq_hz == b.eq_bands[1].freq_hz,
        9 => a.eq_bands[1].gain_db10 == b.eq_bands[1].gain_db10,
        10 => a.eq_bands[1].q_x10 == b.eq_bands[1].q_x10,
        11 => a.eq_bands[2].freq_hz == b.eq_bands[2].freq_hz,
        12 => a.eq_bands[2].gain_db10 == b.eq_bands[2].gain_db10,
        13 => a.eq_bands[2].q_x10 == b.eq_bands[2].q_x10,
        14 => (a.eq_band_types & 2) == (b.eq_band_types & 2),
        15 => a.eq_bands[3].freq_hz == b.eq_bands[3].freq_hz,
        16 => a.eq_bands[3].gain_db10 == b.eq_bands[3].gain_db10,
        17 => a.eq_bands[3].q_x10 == b.eq_bands[3].q_x10,
        _ => true,
    }
}

fn fmt_freq_8(hz: u16) -> [u8; 8] {
    if hz == 0 {
        return *b"OFF     ";
    }
    let mut b = [b' '; 8];
    if hz >= 1000 {
        let tenths = (hz + 50) / 100;
        let whole = tenths / 10;
        let frac = tenths % 10;
        if whole >= 10 {
            b[0] = b'0' + ((whole / 10) as u8);
            b[1] = b'0' + ((whole % 10) as u8);
        } else {
            b[1] = b'0' + (whole as u8);
        }
        b[2] = b'.';
        b[3] = b'0' + (frac as u8);
        b[4] = b'k';
    } else {
        format_i32_right(hz as i32, &mut b[..5]);
        b[5] = b'H';
        b[6] = b'z';
    }
    b
}

fn fmt_tenth_8(v_tenths: i32, signed: bool, suffix: &[u8]) -> [u8; 8] {
    let mut b = [b' '; 8];
    let neg = v_tenths < 0;
    let abs = v_tenths.unsigned_abs();
    let whole = abs / 10;
    let frac = abs % 10;
    let mut p = 0usize;
    if neg {
        b[p] = b'-';
        p += 1;
    } else if signed && v_tenths > 0 {
        b[p] = b'+';
        p += 1;
    }
    if whole >= 10 {
        b[p] = b'0' + ((whole / 10).min(9) as u8);
        p += 1;
    }
    b[p] = b'0' + ((whole % 10) as u8);
    b[p + 1] = b'.';
    b[p + 2] = b'0' + (frac as u8);
    p += 3;
    for &ch in suffix {
        if p < 8 {
            b[p] = ch;
            p += 1;
        }
    }
    b
}

fn exp_item_eq(idx: usize, a: &crate::GlobalSettings, b: &crate::GlobalSettings) -> bool {
    match idx {
        0 => a.exp_source == b.exp_source,
        1 => a.ext_jack_mode == b.ext_jack_mode,
        2 => a.exp_target == b.exp_target,
        3 => a.exp_cal_min == b.exp_cal_min,
        4 => a.exp_cal_max == b.exp_cal_max,
        6 => a.exp2_target == b.exp2_target,
        7 => a.exp2_cal_min == b.exp2_cal_min,
        8 => a.exp2_cal_max == b.exp2_cal_max,
        10 => a.exp_curve == b.exp_curve,
        11 => a.exp_invert == b.exp_invert,
        12 => a.exp_auto_engage == b.exp_auto_engage,
        13 => a.exp2_auto_engage == b.exp2_auto_engage,
        _ => true,
    }
}

fn is_discrete_param_unit(unit: crate::ParamUnit) -> bool {
    use crate::ParamUnit;
    !matches!(
        unit,
        ParamUnit::Percent
            | ParamUnit::Ms
            | ParamUnit::Hz
            | ParamUnit::Db
            | ParamUnit::Dbu
            | ParamUnit::Ratio
            | ParamUnit::Degrees
            | ParamUnit::Q
            | ParamUnit::Decimal1
            | ParamUnit::Plain
    )
}

#[allow(unused_unsafe)]
fn draw_mini_peq5_curve<S: LcdSink>(
    sink: &mut S,
    x: u16,
    y: u16,
    w: u16,
    h: u16,
    enabled: bool,
    params: &[f32; crate::MAX_SLOT_PARAMS],
    bg: u16,
    border: u16,
    curve_col: u16,
    muted: u16,
) {
    unsafe {
        lcd_draw_rect(sink, x, y, w, h, bg);
        draw_box_outline(sink, x, y, w, h, 1, border);
        let mid_y = y + h / 2;
        lcd_draw_rect(sink, x + 2, mid_y, w - 4, 1, border);
        let col = if enabled { curve_col } else { muted };
        let inner_w = (w - 4) as usize;
        let half_h = ((h as i32) / 2 - 2).max(1) as f32;
        let denom = inner_w.saturating_sub(1).max(1) as f32;
        for i in 0..inner_w {
            let t = (i as f32) / denom;
            let ex = t * 9.965_784; // log2(20000 / 20)
            let ei = ex as u32;
            let ef = ex - (ei as f32);
            let ep = 1.0 + ef * (core::f32::consts::LN_2 + ef * (0.240_227 + ef * 0.055_504));
            let freq = 20.0 * f32::from_bits((ei + 127) << 23) * ep;
            let db = crate::dsp::peq5_response_db(params, freq, 48_000.0)
                .clamp(-15.0, 15.0);
            let dy = ((db / 15.0) * half_h) as i32;
            let py = ((mid_y as i32) - dy).clamp((y + 1) as i32, (y + h - 3) as i32) as u16;
            lcd_draw_rect(sink, x + 2 + i as u16, py, 1, 2, col);
        }
    }
}

#[allow(unused_unsafe)]
fn draw_mini_global_eq_curve<S: LcdSink>(
    sink: &mut S,
    x: u16,
    y: u16,
    w: u16,
    h: u16,
    g: &crate::GlobalSettings,
    bg: u16,
    border: u16,
    curve_col: u16,
    muted: u16,
) {
    unsafe {
        lcd_draw_rect(sink, x, y, w, h, bg);
        draw_box_outline(sink, x, y, w, h, 1, border);
        let mid_y = y + h / 2;
        lcd_draw_rect(sink, x + 2, mid_y, w - 4, 1, border);
        let col = if g.eq_enabled { curve_col } else { muted };
        let inner_w = (w - 4) as usize;
        let half_h = ((h as i32) / 2 - 2).max(1) as f32;
        let denom = inner_w.saturating_sub(1).max(1) as f32;
        for i in 0..inner_w {
            let t = (i as f32) / denom;
            let ex = t * 9.965_784; // log2(20000 / 20)
            let ei = ex as u32;
            let ef = ex - (ei as f32);
            let ep = 1.0 + ef * (core::f32::consts::LN_2 + ef * (0.240_227 + ef * 0.055_504));
            let freq = 20.0 * f32::from_bits((ei + 127) << 23) * ep;
            let db = crate::dsp::eval_global_eq_mag_db(g, freq, 48_000.0).clamp(-12.0, 12.0);
            let dy = ((db / 12.0) * half_h) as i32;
            let py = ((mid_y as i32) - dy).clamp((y + 1) as i32, (y + h - 3) as i32) as u16;
            lcd_draw_rect(sink, x + 2 + i as u16, py, 1, 2, col);
        }
    }
}

#[allow(unused_unsafe)]
fn draw_mini_exp_curve<S: LcdSink>(
    sink: &mut S,
    x: u16,
    y: u16,
    w: u16,
    h: u16,
    g: &crate::GlobalSettings,
    live_pct: u8,
    auto_thr: u8,
    bg: u16,
    border: u16,
    curve_col: u16,
    dot_col: u16,
    thr_col: u16,
) {
    unsafe {
        lcd_draw_rect(sink, x, y, w, h, bg);
        draw_box_outline(sink, x, y, w, h, 1, border);
        let inner_w = (w - 4) as usize;
        let inner_h = (h - 4) as usize;
        if auto_thr > 0 {
            let tx = x + 2 + (((auto_thr.min(100) as usize) * inner_w) / 100) as u16;
            lcd_draw_rect(sink, tx.min(x + w - 2), y + 2, 1, h - 4, thr_col);
        }
        for i in 0..inner_w {
            let xn = (i as f32) / (inner_w.saturating_sub(1).max(1) as f32);
            let yn = crate::apply_exp_curve(xn, g.exp_curve, g.exp_invert);
            let px = x + 2 + i as u16;
            let py = y + h - 3 - ((yn * (inner_h.saturating_sub(1) as f32)) as u16);
            lcd_draw_rect(sink, px, py, 1, 1, curve_col);
        }
        let lx = (live_pct.min(100) as f32) * 0.01;
        let ly = crate::apply_exp_curve(lx, g.exp_curve, g.exp_invert);
        let dx = x + 1 + ((lx * (inner_w.saturating_sub(1) as f32)) as u16);
        let dy = y + h - 4 - ((ly * (inner_h.saturating_sub(1) as f32)) as u16);
        lcd_draw_rect(sink, dx.min(x + w - 4), dy.max(y + 1), 3, 3, dot_col);
    }
}

#[inline]
fn int_sqrt_u32(v: u32) -> u32 {
    if v <= 1 {
        return v;
    }
    let mut x = v;
    let mut y = (x + 1) >> 1;
    while y < x {
        x = y;
        y = (x + v / x) >> 1;
    }
    x
}

#[allow(unused_unsafe)]
fn draw_circle_ring<S: LcdSink>(sink: &mut S, cx: i32, cy: i32, r: i32, col: u16) {
    let r2 = r * r;
    let diag = (r * 72 + 50) / 100;
    for d in 0..=diag {
        let rem = (r2 - d * d).max(0) as u32;
        let q = int_sqrt_u32(rem) as i32;
        for &(px, py) in &[
            (cx + d, cy + q),
            (cx - d, cy + q),
            (cx + d, cy - q),
            (cx - d, cy - q),
            (cx + q, cy + d),
            (cx - q, cy + d),
            (cx + q, cy - d),
            (cx - q, cy - d),
        ] {
            unsafe { lcd_draw_rect(sink, px.max(0) as u16, py.max(0) as u16, 1, 1, col) };
        }
    }
}

#[allow(unused_unsafe)]
fn draw_mini_dual_mic_cab_cone<S: LcdSink>(
    sink: &mut S,
    params: &[f32; crate::MAX_SLOT_PARAMS],
    card_bg: u16,
    border: u16,
    muted: u16,
    white: u16,
    cyan: u16,
    amber: u16,
    dim_col: u16,
) {
    use crate::cab_sim::{CabMicModel, WhiteboxCabId};
    unsafe {
        lcd_draw_rect(sink, 8, 66, 304, 60, card_bg);
        draw_box_outline(sink, 8, 66, 304, 60, 1, border);

        let cx = 42i32;
        let cy = 96i32;
        // Crosshair + concentric speaker cone + dust cap
        lcd_draw_rect(sink, (cx - 24) as u16, cy as u16, 49, 1, border);
        lcd_draw_rect(sink, cx as u16, (cy - 24) as u16, 1, 49, border);
        draw_circle_ring(sink, cx, cy, 24, muted);
        draw_circle_ring(sink, cx, cy, 16, border);
        draw_circle_ring(sink, cx, cy, 7, dim_col);

        let vol_a = if params[4].is_finite() { (params[4].clamp(0.0, 100.0) + 0.5) as i32 } else { 80 };
        let vol_b = if params[5].is_finite() { (params[5].clamp(0.0, 100.0) + 0.5) as i32 } else { 50 };
        let cab = WhiteboxCabId::from_u8(if params[6].is_finite() { (params[6].max(0.0) + 0.5) as u8 } else { 0 });
        let mic_a = CabMicModel::from_u8(if params[7].is_finite() { (params[7].max(0.0) + 0.5) as u8 } else { 0 });
        let pos_a = if params[8].is_finite() { params[8].clamp(0.0, 100.0) } else { 25.0 };
        let dst_a = if params[9].is_finite() { params[9].clamp(0.0, 100.0) } else { 20.0 };
        let mic_b = CabMicModel::from_u8(if params[10].is_finite() { (params[10].max(0.0) + 0.5) as u8 } else { 1 });
        let pos_b = if params[11].is_finite() { params[11].clamp(0.0, 100.0) } else { 55.0 };
        let dst_b = if params[12].is_finite() { params[12].clamp(0.0, 100.0) } else { 30.0 };
        let flags = if params[13].is_finite() { (params[13].clamp(0.0, 7.0) + 0.5) as u8 } else { 0 };
        let off_a = (flags & 1) != 0;
        let off_b = (flags & 2) != 0;
        let ph_b = (flags & 4) != 0;
        let room_mix = if params[14].is_finite() { (params[14].clamp(0.0, 100.0) + 0.5) as i32 } else { 15 };

        let col_a = if vol_a > 0 { cyan } else { dim_col };
        let col_b = if vol_b > 0 { amber } else { dim_col };
        let ax = (cx + ((pos_a * 0.21) as i32)).clamp(cx, cx + 22) as u16;
        let ay = (cy - (((dst_a - 35.0) * 0.16) as i32)).clamp(cy - 20, cy + 20) as u16;
        let bx = (cx - ((pos_b * 0.21) as i32)).clamp(cx - 22, cx) as u16;
        let by = (cy + (((dst_b - 35.0) * 0.16) as i32)).clamp(cy - 20, cy + 20) as u16;
        draw_box_outline(sink, ax.saturating_sub(3), ay.saturating_sub(3), 7, 7, 1, col_a);
        lcd_draw_rect(sink, ax.saturating_sub(1), ay.saturating_sub(1), 3, 3, if vol_a > 0 { white } else { dim_col });
        draw_box_outline(sink, bx.saturating_sub(3), by.saturating_sub(3), 7, 7, 1, col_b);
        lcd_draw_rect(sink, bx.saturating_sub(1), by.saturating_sub(1), 3, 3, if vol_b > 0 { white } else { dim_col });

        let mut line_a = *b"A:57  100% P: 25% D: 20%   ";
        let tag_a = mic_a.num_tag().as_bytes();
        line_a[2..2 + tag_a.len().min(3)].copy_from_slice(&tag_a[..tag_a.len().min(3)]);
        if tag_a.len() == 2 {
            line_a[4] = b' ';
        }
        format_i32_right(vol_a, &mut line_a[6..9]);
        format_i32_right((pos_a + 0.5) as i32, &mut line_a[13..16]);
        format_i32_right((dst_a + 0.5) as i32, &mut line_a[20..23]);
        if off_a {
            line_a[25..27].copy_from_slice(b"45");
        }
        lcd_draw_bytes(sink, 76, 73, &line_a, col_a, card_bg, 1);

        let mut line_b = *b"B:121  50% P: 55% D: 30%   ";
        let tag_b = mic_b.num_tag().as_bytes();
        line_b[2..2 + tag_b.len().min(3)].copy_from_slice(&tag_b[..tag_b.len().min(3)]);
        if tag_b.len() == 2 {
            line_b[4] = b' ';
        }
        format_i32_right(vol_b, &mut line_b[6..9]);
        format_i32_right((pos_b + 0.5) as i32, &mut line_b[13..16]);
        format_i32_right((dst_b + 0.5) as i32, &mut line_b[20..23]);
        if ph_b {
            line_b[25..27].copy_from_slice(b"PI");
        } else if off_b {
            line_b[25..27].copy_from_slice(b"45");
        }
        lcd_draw_bytes(sink, 76, 91, &line_b, col_b, card_bg, 1);

        let mut line_c = *b"Cab:                Rm:  0%";
        let cname = cab.label().as_bytes();
        let ctake = cname.len().min(15);
        line_c[4..4 + ctake].copy_from_slice(&cname[..ctake]);
        format_i32_right(room_mix, &mut line_c[23..26]);
        lcd_draw_bytes(sink, 76, 109, &line_c, muted, card_bg, 1);
    }
}

fn fmt_auto_eng_8(v: u8) -> [u8; 8] {
    if v == 0 {
        *b"OFF     "
    } else {
        let mut b = [b' '; 8];
        format_i32_right(v.min(100) as i32, &mut b[..5]);
        b[5] = b'%';
        b
    }
}

fn fmt_pct_8(v: u8) -> [u8; 8] {
    let mut b = [b' '; 8];
    format_i32_right(v.clamp(10, 100) as i32, &mut b[..5]);
    b[5] = b'%';
    b
}

fn fmt_pct_0_8(v: u8) -> [u8; 8] {
    let mut b = [b' '; 8];
    format_i32_right(v.min(100) as i32, &mut b[..5]);
    b[5] = b'%';
    b
}

/// Draws the OpenGP150 Studio Grid UI on the 320x240 ST7789V LCD using
/// differential updates so changing values never clears/flickers the screen or stalls audio ISR.
#[allow(unused_unsafe)]
pub fn render_ui_frame<S: LcdSink>(sink: &mut S, cache: &mut UiRenderCache, state: &LcdUiState<'_>, full_clear: bool) {
    const BG: u16 = rgb565(8, 8, 10);            // #08080A Signal canvas obsidian
    const TOP_BG: u16 = rgb565(20, 21, 24);      // #141518 Matte header/chrome
    const CARD_BG: u16 = rgb565(28, 30, 34);     // #1C1E22 Card surface
    const ROW_SEL_BG: u16 = rgb565(38, 42, 50);
    const EDIT_BG: u16 = rgb565(56, 38, 16);
    const BORDER: u16 = rgb565(42, 45, 52);      // #2A2D34 Hairline
    const WIRE: u16 = rgb565(108, 112, 122);     // #6C707A Signal wire
    const EMPTY_COL: u16 = rgb565(74, 78, 88);   // #4A4E58 Empty outline
    const TILE_BG: u16 = rgb565(18, 20, 24);
    const TILE_BYP_BG: u16 = rgb565(12, 13, 16);
    const AMP_MIX_COL: u16 = rgb565(236, 64, 122); // #EC407A Dual parallel Amp Mix
    const WHITE: u16 = rgb565(242, 244, 248);
    const MUTED: u16 = rgb565(138, 144, 156);
    const CYAN: u16 = rgb565(41, 182, 246);      // #29B6F6 Modulation / Accent
    const BLUE: u16 = rgb565(41, 182, 246);
    const GREEN: u16 = rgb565(67, 209, 88);      // #43D158 Delay / OK
    const AMBER: u16 = rgb565(232, 197, 71);     // #E8C547 Comp / Preset / Warn
    const RED: u16 = rgb565(229, 57, 53);        // #E53935 Amp / Critical
    const DIM_PILL: u16 = rgb565(16, 18, 22);

    use crate::{CAT_USB_FX_LOOP, CATEGORY_COUNT, USB_MODE_FX_LOOP};
    // Order MUST match categories 0..13 (`PRE..VOL`, `12=AMIX`, `13=USB`) & Suite category palette.
    const BLOCK_NAMES: [&[u8; 3]; CATEGORY_COUNT] = [
        b"PRE", b"WAH", b"DST", b"NAM", b"AMP", b"NR ", b"CAB", b"EQ ", b"MOD", b"DLY", b"RVB",
        b"VOL", b"MIX", b"USB",
    ];
    const BLOCK_COLORS: [u16; CATEGORY_COUNT] = [
        rgb565(232, 197, 71),  // PRE/Comp  #E8C547
        rgb565(232, 197, 71),  // WAH       #E8C547
        rgb565(245, 130, 32),  // DST/Drive #F58220
        rgb565(229, 57, 53),   // NAM       #E53935
        rgb565(229, 57, 53),   // AMP       #E53935
        rgb565(232, 197, 71),  // NR/Gate   #E8C547
        rgb565(216, 67, 57),   // CAB/IR    #D84339
        rgb565(38, 166, 154),  // EQ        #26A69A
        rgb565(41, 182, 246),  // MOD       #29B6F6
        rgb565(67, 209, 88),   // DLY       #43D158
        rgb565(255, 112, 67),  // RVB       #FF7043
        rgb565(156, 163, 175), // VOL       #9CA3AF
        AMP_MIX_COL,           // AMP MIX   #EC407A
        rgb565(64, 230, 214),  // USB loop
    ];
    const NOTE_NAMES: [&[u8; 2]; 12] = [
        b"C ", b"C#", b"D ", b"D#", b"E ", b"F ", b"F#", b"G ", b"G#", b"A ", b"A#", b"B ",
    ];

    let sel = (state.selected_block as usize).min(11);
    let sel_cat = (state.block_categories[sel] as usize).min(CATEGORY_COUNT - 1);
    let preset_name = extract_preset_name(state.preset_name);
    let preview_vals = extract_preview_vals(state.selected_effect_id, sel, state.block_params);
    let cur_snap = CachedUiState {
        slot: state.slot,
        preset_name,
        active_mask: state.active_mask,
        empty_mask: state.empty_mask,
        amp_mix_mask: state.amp_mix_mask,
        amp_mix_active: state.amp_mix_active,
        order: *state.order,
        block_categories: *state.block_categories,
        block_routes: *state.block_routes,
        usb_configured: state.usb_configured,
        cpu_pct: state.cpu_pct,
        dsp_warn: state.dsp_warn,
        tuner_enabled: state.tuner_enabled,
        tuner_mode: state.tuner_mode,
        tuner_midi_note: state.tuner_midi_note,
        tuner_octave: state.tuner_octave,
        tuner_cents: state.tuner_cents,
        drum_enabled: state.drum_enabled,
        drum_bpm: state.drum_bpm,
        drum_style: state.drum_style,
        drum_subdivision: state.drum_subdivision,
        drum_volume: state.drum_volume,
        drum_sync: state.drum_sync,
        drum_cursor: state.drum_cursor,
        bootloader_mode: state.bootloader_mode,
        page: state.page,
        selected_block: sel as u8,
        selected_effect_id: state.selected_effect_id,
        selected_model_label: *state.selected_model_label,
        preview_vals,
        block_params: *state.block_params,
        param_cursor: state.param_cursor,
        param_scroll: state.param_scroll,
        param_editing: state.param_editing,
        global: *state.global,
        usb_loop_status: state.usb_loop_status,
        usb_loop_diag: state.usb_loop_diag,
        ext_host: state.ext_host,
        ext_host_cursor: state.ext_host_cursor,
        global_subpage: state.global_subpage,
        global_cursor: state.global_cursor,
        global_eq_cursor: state.global_eq_cursor,
        exp_cursor: state.exp_cursor,
        exp_pct: state.exp_pct,
        exp_raw: state.exp_raw,
        exp2_pct: state.exp2_pct,
        exp2_raw: state.exp2_raw,
        exp_cal_step: state.exp_cal_step,
        exp_cal_target: state.exp_cal_target,
        exp_draft_dirty: state.exp_draft_dirty,
        save_banner: state.save_banner,
        bt_active: state.bt_active,
        save_name: *state.save_name,
        save_cursor: state.save_cursor,
        meter_level: state.meter_level.min(100),
        meter_clip: state.meter_clip,
        preset_dirty: state.preset_dirty,
        gr_db_x10: state.gr_db_x10.min(300),
        battery_pct: state.battery_pct,
        battery_charging: state.battery_charging,
        stomp_active_mask: state.stomp_active_mask,
        midi_learn_active: state.midi_learn_active,
        clock_bpm: state.clock_bpm,
        stomp_cfg_hash: stomp_cfg_digest(state.midi_cfg),
        ota_pct: state.ota_pct,
        active_scene: state.active_scene,
        looper: state.looper,
        cpu_guard_banner: state.cpu_guard_banner,
        stomp_help_open: state.stomp_help_open,
        help_page: state.help_page,
        mode_toast_hash: state.mode_toast.map(|t| t.first().copied().unwrap_or(0) ^ (t.len() as u8)).unwrap_or(0),
        tap_tempo_active: state.tap_tempo_active,
        tap_blink_on: state.tap_blink_on,
        exp1_b_active: state.exp1_b_active,
        auto_trim_rem_ms: state.auto_trim_rem_ms,
        auto_trim_peak: state.auto_trim_peak,
        auto_trim_live_peak: state.auto_trim_live_peak,
        auto_trim_rec_db: state.auto_trim_rec_db,
        factory_reset_arm: state.factory_reset_arm,
    };

    unsafe {
        let prev_opt = cache.prev;
        let page_changed = prev_opt.map(|p| p.page != state.page).unwrap_or(true);
        let cal_mode_changed = prev_opt
            .map(|p| {
                state.page == UiPage::ExpMenu && ((p.exp_cal_step == 0) != (state.exp_cal_step == 0))
            })
            .unwrap_or(false);
        let ota_mode_changed = prev_opt
            .map(|p| p.ota_pct.is_some() != state.ota_pct.is_some())
            .unwrap_or(false);
        let toast_dismissed = prev_opt
            .map(|p| p.mode_toast_hash != 0 && cur_snap.mode_toast_hash == 0)
            .unwrap_or(false);
        let global_subpage_changed = prev_opt
            .map(|p| state.page == UiPage::GlobalMenu && p.global_subpage != state.global_subpage)
            .unwrap_or(false);
        let redraw_all = full_clear
            || prev_opt.is_none()
            || page_changed
            || global_subpage_changed
            || cal_mode_changed
            || ota_mode_changed
            || toast_dismissed
            || prev_opt.map(|p| p.bootloader_mode != state.bootloader_mode).unwrap_or(false);

        let prev = prev_opt.unwrap_or(cur_snap);

        if redraw_all && state.page != UiPage::StompGig {
            if full_clear
                || prev_opt.is_none()
                || page_changed
                || global_subpage_changed
                || ota_mode_changed
                || prev.bootloader_mode != state.bootloader_mode
            {
                lcd_draw_rect(sink, 0, 0, LCD_WIDTH, LCD_HEIGHT, BG);
                lcd_draw_rect(sink, 0, 0, LCD_WIDTH, 26, TOP_BG);
                lcd_draw_rect(sink, 0, 26, LCD_WIDTH, 1, BORDER);
            } else if cal_mode_changed {
                lcd_draw_rect(sink, 0, 62, LCD_WIDTH, LCD_HEIGHT - 62, BG);
            }
        }

        if state.page == UiPage::StompGig && redraw_all {
            lcd_draw_rect(sink, 0, 0, LCD_WIDTH, LCD_HEIGHT, BG);
        }

        // Top bar (0..26) - non-overlapping HX/QC layout (skipped on full-screen Stomp Deck):
        // Left (6..180): P001 + Preset Name on Home, or page title on subpages.
        // Right (184..314): BT | USB | CPU mini bar | Battery icon + %
        if state.page != UiPage::StompGig && (redraw_all
            || state.save_banner != prev.save_banner
            || state.cpu_guard_banner != prev.cpu_guard_banner
            || state.preset_dirty != prev.preset_dirty
            || page_changed
            || global_subpage_changed
            || (state.page == UiPage::Home && (state.slot != prev.slot || preset_name != prev.preset_name)))
        {
            lcd_draw_rect(sink, 4, 4, 178, 18, TOP_BG);
            if state.save_banner {
                lcd_draw_bytes(sink, 6, 6, b"SAVED FLASH!", GREEN, TOP_BG, 2);
            } else if state.cpu_guard_banner {
                lcd_draw_bytes(sink, 6, 6, b"EXT->TRB GRD", AMBER, TOP_BG, 2);
            } else if state.page == UiPage::Home {
                let mut slot_buf = [b'P', b'0', b'0', b'1', b' '];
                format_u16_pad(
                    crate::normalize_preset_slot(state.slot),
                    &mut slot_buf[1..4],
                    3,
                );
                if state.preset_dirty {
                    slot_buf[4] = b'*';
                }
                lcd_draw_bytes(sink, 6, 6, &slot_buf, AMBER, TOP_BG, 2);
                lcd_draw_bytes(sink, 68, 6, &preset_name[..9], WHITE, TOP_BG, 2);
            } else {
                let title: &[u8] = match state.page {
                    UiPage::Home => b"OPENGP150   ",
                    UiPage::BlockParams => {
                        if state.preset_dirty {
                            b"BLOCK EDIT* "
                        } else {
                            b"BLOCK PARAMS"
                        }
                    }
                    UiPage::EditChain => {
                        if state.preset_dirty {
                            b"CHAIN EDIT* "
                        } else {
                            b"CHAIN EDITOR"
                        }
                    }
                    UiPage::GlobalMenu => match state.global_subpage {
                        None => b"GLOBAL SETUP",
                        Some(0) => b"SETUP:AUDIO ",
                        Some(1) => b"SETUP:CALIB ",
                        Some(2) => b"SETUP:MIDI  ",
                        Some(3) => b"SETUP:ENGINE",
                        Some(4) => b"SETUP:LOOPER",
                        Some(_) => b"SETUP:SYSTEM",
                    },
                    UiPage::GlobalEqMenu => b"GLOBAL EQ   ",
                    UiPage::ExpMenu => b"EXP PEDAL   ",
                    UiPage::StompGig => b"STOMP DECK  ",
                    UiPage::Looper => b"LOOPER 180s ",
                    UiPage::DrumMenu => b"DRUM / BPM  ",
                    UiPage::HelpGuide => b"HELP GUIDE  ",
                    UiPage::SavePrompt => b"SAVE PRESET ",
                    UiPage::SetlistDeck => b"SETLIST     ",
                    UiPage::AutoTrimWizard => b"GAIN CALIB  ",
                };
                lcd_draw_bytes(sink, 6, 6, title, CYAN, TOP_BG, 2);
            }
        }

        if state.page != UiPage::StompGig && (redraw_all || state.bt_active != prev.bt_active) {
            let (bt_txt, bt_col) = if state.bt_active {
                (b"BT", BLUE)
            } else {
                (b"BT", EMPTY_COL)
            };
            lcd_draw_bytes(sink, 185, 9, bt_txt, bt_col, TOP_BG, 1);
        }
        if state.page != UiPage::StompGig && (redraw_all || state.usb_configured != prev.usb_configured) {
            let usb_fg = if state.usb_configured { GREEN } else { MUTED };
            lcd_draw_bytes(sink, 202, 9, b"USB", usb_fg, TOP_BG, 1);
        }
        // Compact CPU mini bar (x=226..254, y=8..17) — redraws on every 1px step or color threshold change.
        let cpu_px = |pct: u8| -> u16 { (((pct.min(100) as u16) * 24 + 50) / 100).clamp(1, 24) };
        let cpu_bar_col = |warn: u8, pct: u8| -> u16 {
            if warn >= 2 || pct >= 88 {
                RED
            } else if warn == 1 || pct >= 70 {
                AMBER
            } else {
                GREEN
            }
        };
        let fill_w = cpu_px(state.cpu_pct);
        let prev_fill_w = cpu_px(prev.cpu_pct);
        let bar_col = cpu_bar_col(state.dsp_warn, state.cpu_pct);
        let prev_bar_col = cpu_bar_col(prev.dsp_warn, prev.cpu_pct);
        if state.page != UiPage::StompGig && (redraw_all
            || fill_w != prev_fill_w
            || bar_col != prev_bar_col
            || state.dsp_warn != prev.dsp_warn)
        {
            let border_col = if state.dsp_warn >= 2 { RED } else { BORDER };
            draw_box_outline(sink, 226, 8, 28, 9, 1, border_col);
            draw_h_bar(sink, 228, 10, 24, 5, fill_w, bar_col, BG);
        }

        let bat_style = |pct_val: u8, chg: bool| -> (bool, u8, u16) {
            let valid = pct_val <= 100;
            let p = if valid { pct_val } else { 0 };
            let col = if chg {
                CYAN
            } else if !valid {
                MUTED
            } else if p <= 20 {
                RED
            } else if p <= 50 {
                AMBER
            } else {
                GREEN
            };
            (valid, p, col)
        };
        let (pct_valid, pct, bat_col) = bat_style(state.battery_pct, state.battery_charging);
        let (_, _, prev_bat_col) = bat_style(prev.battery_pct, prev.battery_charging);
        if state.page != UiPage::StompGig && (redraw_all
            || state.battery_pct != prev.battery_pct
            || state.battery_charging != prev.battery_charging)
        {
            if redraw_all || bat_col != prev_bat_col {
                draw_box_outline(sink, 260, 8, 13, 9, 1, bat_col);
                lcd_draw_rect(sink, 273, 10, 2, 5, bat_col);
            }
            let fill_w = if pct_valid {
                (((pct as u16) * 9 + 50) / 100).clamp(1, 9)
            } else {
                0
            };
            draw_h_bar(sink, 262, 10, 9, 5, fill_w, bat_col, TOP_BG);
            let mut text = *b"     ";
            if pct_valid {
                let mut nbuf = [b' '; 3];
                format_i32_right(pct as i32, &mut nbuf);
                let mut pos = 0usize;
                for &ch in &nbuf {
                    if ch != b' ' {
                        text[pos] = ch;
                        pos += 1;
                    }
                }
                text[pos] = b'%';
                pos += 1;
                if state.battery_charging && pos < text.len() {
                    text[pos] = b'+';
                }
            } else {
                text[..3].copy_from_slice(b"--%");
            }
            lcd_draw_bytes(sink, 278, 9, &text, bat_col, TOP_BG, 1);
        }

        if state.bootloader_mode {
            if redraw_all {
                lcd_draw_rect(sink, 0, 27, LCD_WIDTH, LCD_HEIGHT - 27, BG);
                lcd_draw_rect(sink, 8, 84, 304, 72, CARD_BG);
                lcd_draw_bytes(sink, 28, 112, b"BOOTLOADER / DFU...", AMBER, CARD_BG, 2);
            }
            if let Some(toast) = state.mode_toast {
            lcd_draw_rect(sink, 72, 102, 176, 36, rgb565(18, 22, 28));
            draw_box_outline(sink, 72, 102, 176, 36, 2, AMBER);
            let tx = 160u16.saturating_sub((toast.len() as u16 * 12) / 2);
            lcd_draw_bytes(sink, tx, 113, toast, AMBER, rgb565(18, 22, 28), 2);
        }

        cache.prev = Some(cur_snap);
            return;
        }

        if let Some(ota_pct_raw) = state.ota_pct {
            let pct = ota_pct_raw.min(100);
            if redraw_all {
                lcd_draw_rect(sink, 0, 27, LCD_WIDTH, LCD_HEIGHT - 27, BG);
                lcd_draw_rect(sink, 8, 68, 304, 104, CARD_BG);
                draw_box_outline(sink, 8, 68, 304, 104, 1, CYAN);
            }
            if redraw_all || prev.ota_pct != Some(ota_pct_raw) {
                lcd_draw_rect(sink, 14, 86, 292, 24, CARD_BG);
                if pct >= 100 {
                    lcd_draw_bytes(sink, 24, 90, b"VERIFIED! REBOOTING...", GREEN, CARD_BG, 2);
                } else {
                    let mut title = *b"OTA UPDATE   0%     ";
                    let mut nbuf = [b' '; 3];
                    format_i32_right(pct as i32, &mut nbuf);
                    title[11..14].copy_from_slice(&nbuf);
                    lcd_draw_bytes(sink, 36, 90, &title[..15], AMBER, CARD_BG, 2);
                }
                draw_box_outline(sink, 24, 128, 272, 18, 1, BORDER);
                let fill_w = ((pct as u16) * 268) / 100;
                draw_h_bar(sink, 
                    26,
                    130,
                    268,
                    14,
                    fill_w,
                    if pct >= 100 { GREEN } else { CYAN },
                    BG,
                );
            }
            if let Some(toast) = state.mode_toast {
            lcd_draw_rect(sink, 72, 102, 176, 36, rgb565(18, 22, 28));
            draw_box_outline(sink, 72, 102, 176, 36, 2, AMBER);
            let tx = 160u16.saturating_sub((toast.len() as u16 * 12) / 2);
            lcd_draw_bytes(sink, tx, 113, toast, AMBER, rgb565(18, 22, 28), 2);
        }

        cache.prev = Some(cur_snap);
            return;
        }

        match state.page {
            UiPage::Home => {
                // Signal chain canvas wires (drawn once + restored cleanly around selection)
                if redraw_all {
                    // IN terminal + row 0 trunk
                    lcd_draw_rect(sink, 4, 48, 6, 8, CYAN);
                    lcd_draw_rect(sink, 10, 51, 6, 2, WIRE);
                    // Right-turn serpentine wire -> mid line -> left-turn -> row 1 -> OUT terminal
                    lcd_draw_rect(sink, 305, 51, 9, 2, WIRE);
                    lcd_draw_rect(sink, 312, 51, 2, 30, WIRE);
                    lcd_draw_rect(sink, 6, 79, 308, 2, WIRE);
                    lcd_draw_rect(sink, 6, 79, 2, 30, WIRE);
                    lcd_draw_rect(sink, 6, 107, 10, 2, WIRE);
                    lcd_draw_rect(sink, 305, 107, 7, 2, WIRE);
                    lcd_draw_rect(sink, 310, 104, 6, 8, GREEN);
                }

                // Dual parallel `A/B DUAL` indicator on the mid serpentine wire when Amp Mix is active
                if redraw_all || state.amp_mix_active != prev.amp_mix_active {
                    if state.amp_mix_active {
                        lcd_draw_rect(sink, 120, 74, 80, 12, TILE_BG);
                        draw_box_outline(sink, 120, 74, 80, 12, 1, AMP_MIX_COL);
                        lcd_draw_bytes(sink, 130, 77, b"AMP MIX A/B", AMP_MIX_COL, TILE_BG, 1);
                    } else {
                        lcd_draw_rect(sink, 120, 74, 80, 12, BG);
                        lcd_draw_rect(sink, 120, 79, 80, 2, WIRE);
                    }
                }

                // 12 chain icon tiles in 2x6 serpentine order (`bx = 16 + col*49`, row0 `y=34`, row1 `y=90`, tile `44x38`)
                let prev_sel = (prev.selected_block as usize).min(11);
                for pos in 0..12usize {
                    let col = (pos % 6) as u16;
                    let row = (pos / 6) as u16;
                    let bx = 16 + col * 49;
                    let by = 34 + row * 56;

                    let slot = (state.order[pos] as usize).min(11);
                    let cat = (state.block_categories[slot] as usize).min(CATEGORY_COUNT - 1);
                    let route = state.block_routes[slot].min(2);
                    let is_empty = ((state.empty_mask >> slot) & 1) != 0;
                    let is_mix = !is_empty && ((state.amp_mix_mask >> slot) & 1) != 0;
                    let on = !is_empty && ((state.active_mask >> slot) & 1) != 0;
                    let is_sel = slot == sel;

                    let p_slot = (prev.order[pos] as usize).min(11);
                    let p_cat = (prev.block_categories[p_slot] as usize).min(CATEGORY_COUNT - 1);
                    let p_route = prev.block_routes[p_slot].min(2);
                    let was_empty = ((prev.empty_mask >> p_slot) & 1) != 0;
                    let was_mix = !was_empty && ((prev.amp_mix_mask >> p_slot) & 1) != 0;
                    let was_on = !was_empty && ((prev.active_mask >> p_slot) & 1) != 0;
                    let was_sel = p_slot == prev_sel;

                    let tile_changed = redraw_all
                        || slot != p_slot
                        || cat != p_cat
                        || route != p_route
                        || on != was_on
                        || is_empty != was_empty
                        || is_mix != was_mix;
                    if tile_changed {
                        if is_empty {
                            lcd_draw_rect(sink, bx, by, 44, 38, BG);
                            draw_box_outline(sink, bx, by, 44, 38, 1, EMPTY_COL);
                            lcd_draw_icon_16x12(sink, bx + 14, by + 10, &BLOCK_ICONS_16X12[CATEGORY_COUNT], EMPTY_COL, BG);
                            lcd_draw_bytes(sink, bx + 13, by + 26, b"---", EMPTY_COL, BG, 1);
                        } else {
                            let base_col = if is_mix { AMP_MIX_COL } else { BLOCK_COLORS[cat] };
                            let col_fg = if on { base_col } else { dim_rgb565(base_col) };
                            let tbg = if on { TILE_BG } else { TILE_BYP_BG };
                            lcd_draw_rect(sink, bx, by, 44, 38, tbg);
                            draw_box_outline(sink, bx, by, 44, 38, 1, col_fg);
                            lcd_draw_rect(sink, bx + 1, by + 1, 42, 3, col_fg);
                            let icon_idx = if is_mix { 12 } else { cat };
                            lcd_draw_icon_16x12(sink, bx + 14, by + 7, &BLOCK_ICONS_16X12[icon_idx], col_fg, tbg);
                            let tag = if is_mix { b"MIX" } else { BLOCK_NAMES[cat] };
                            lcd_draw_bytes(sink, 
                                bx + 13,
                                by + 24,
                                tag,
                                if on { WHITE } else { MUTED },
                                tbg,
                                1,
                            );
                            if route == 1 {
                                lcd_draw_rect(sink, bx + 2, by + 34, 18, 2, CYAN);
                            } else if route == 2 {
                                lcd_draw_rect(sink, bx + 24, by + 34, 18, 2, AMBER);
                            }
                        }
                    }
                    if redraw_all || tile_changed || is_sel != was_sel {
                        draw_box_outline(sink, 
                            bx - 2,
                            by - 2,
                            48,
                            42,
                            2,
                            if is_sel { WHITE } else { BG },
                        );
                        // Keep adjacent 2px signal wire flush against either the tile or white selection frame
                        let l_start = bx.saturating_sub(if col == 0 { 6 } else { 5 });
                        let l_end = if is_sel { bx - 2 } else { bx };
                        if l_end > l_start {
                            lcd_draw_rect(sink, l_start, by + 17, l_end - l_start, 2, WIRE);
                        }
                        if col == 5 {
                            let r_start = if is_sel { bx + 46 } else { bx + 44 };
                            let r_end = bx + 49;
                            if r_end > r_start {
                                lcd_draw_rect(sink, r_start, by + 17, r_end - r_start, 2, WIRE);
                            }
                        }
                    }
                }

                // Focused block model subtitle banner (y = 136..164)
                let sel_empty = ((state.empty_mask >> sel) & 1) != 0;
                let prev_sel_empty = ((prev.empty_mask >> prev_sel) & 1) != 0;
                let sel_on = !sel_empty && ((state.active_mask >> sel) & 1) != 0;
                let prev_sel_on = !prev_sel_empty && ((prev.active_mask >> prev_sel) & 1) != 0;
                let sel_route = state.block_routes[sel].min(2);
                let prev_sel_cat = (prev.block_categories[prev_sel] as usize).min(CATEGORY_COUNT - 1);
                let prev_sel_route = prev.block_routes[prev_sel].min(2);
                let sel_is_mix = !sel_empty && ((state.amp_mix_mask >> sel) & 1) != 0;
                let sel_accent = if sel_empty {
                    EMPTY_COL
                } else if sel_is_mix {
                    AMP_MIX_COL
                } else {
                    BLOCK_COLORS[sel_cat]
                };

                if redraw_all
                    || sel != prev_sel
                    || sel_cat != prev_sel_cat
                    || sel_on != prev_sel_on
                    || sel_route != prev_sel_route
                    || sel_empty != prev_sel_empty
                    || state.selected_effect_id != prev.selected_effect_id
                    || *state.selected_model_label != prev.selected_model_label
                    || state.active_scene != prev.active_scene
                {
                    lcd_draw_rect(sink, 8, 136, 304, 27, CARD_BG);
                    draw_box_outline(sink, 8, 136, 304, 27, 1, BORDER);
                    lcd_draw_rect(sink, 8, 136, 4, 27, sel_accent);
                    if sel_empty {
                        lcd_draw_bytes(sink, 16, 143, b"Empty Slot   ", MUTED, CARD_BG, 2);
                        lcd_draw_bytes(sink, 258, 146, b"[EMPTY]", EMPTY_COL, CARD_BG, 1);
                    } else {
                        let lbl_str = crate::decode_cstr(state.selected_model_label).trim();
                        let fallback = crate::model_name(
                            sel_cat,
                            crate::effect_model_from_id(state.selected_effect_id, sel),
                        ).1;
                        let full_name = if !lbl_str.is_empty() { lbl_str } else { fallback };
                        let mut m_buf = [b' '; 13];
                        copy_label(&mut m_buf, full_name.as_bytes());
                        lcd_draw_bytes(sink, 16, 143, &m_buf, WHITE, CARD_BG, 2);
                        let mut st = *b"[ON ] L+R";
                        if !sel_on {
                            st[1..4].copy_from_slice(b"BYP");
                        }
                        st[6..9].copy_from_slice(if sel_cat == CAT_USB_FX_LOOP { b"L+R" } else { route_badge_3(sel_route) });
                        lcd_draw_bytes(sink, 248, 146, &st, if sel_on { GREEN } else { AMBER }, CARD_BG, 1);
                    }
                    let def_scene_colors = [CYAN, AMBER, AMP_MIX_COL, GREEN];
                    let act = state.active_scene.min(3) as usize;
                    for si in 0..4usize {
                        let is_act = si == act;
                        let sx = 176 + (si as u16) * 17;
                        let sc_code = state.global.scene_led_colors[si];
                        let sc_col = match sc_code {
                            1 => RED,
                            2 => GREEN,
                            3 => AMBER,
                            4 => rgb565(72, 148, 255),
                            5 => AMP_MIX_COL,
                            6 => CYAN,
                            _ => def_scene_colors[si],
                        };
                        let s_bg = if is_act { sc_col } else { TOP_BG };
                        let s_fg = if is_act { BG } else { MUTED };
                        let tag = [b'S', b'1' + (si as u8)];
                        lcd_draw_rect(sink, sx, 143, 16, 13, s_bg);
                        lcd_draw_bytes(sink, sx + 2, 146, &tag, s_fg, s_bg, 1);
                    }
                }

                // Bottom quick strip (y = 169..240)
                let tuner_toggled = !redraw_all && (state.tuner_enabled != prev.tuner_enabled);
                let panel_fresh = redraw_all || tuner_toggled;
                if panel_fresh {
                    lcd_draw_rect(sink, 0, 168, LCD_WIDTH, 1, BORDER);
                    lcd_draw_rect(sink, 0, 169, LCD_WIDTH, 71, TOP_BG);
                }

                if state.tuner_enabled {
                    let has_note = state.tuner_midi_note < 12;
                    let prev_has_note = prev.tuner_midi_note < 12;
                    let in_tune = has_note && state.tuner_cents.abs() <= 5;
                    let was_in_tune = prev_has_note && prev.tuner_cents.abs() <= 5;
                    if panel_fresh
                        || state.tuner_mode != prev.tuner_mode
                    {
                        if state.tuner_mode == 2 {
                            lcd_draw_rect(sink, 14, 171, 56, 13, RED);
                            lcd_draw_bytes(sink, 24, 174, b"MUTED", WHITE, RED, 1);
                        } else {
                            lcd_draw_rect(sink, 14, 171, 56, 13, rgb565(18, 62, 74));
                            lcd_draw_bytes(sink, 20, 174, b"BYPASS", CYAN, rgb565(18, 62, 74), 1);
                        }
                        lcd_draw_bytes(sink, 82, 227, b"[A] MUTE/BYP   [B] EXIT", MUTED, TOP_BG, 1);
                    }
                    if panel_fresh
                        || state.tuner_midi_note != prev.tuner_midi_note
                        || state.tuner_octave != prev.tuner_octave
                        || in_tune != was_in_tune
                    {
                        let (note_str, note_col) = if has_note {
                            let note = NOTE_NAMES[state.tuner_midi_note as usize];
                            let oct = b'0' + (state.tuner_octave.clamp(0, 9) as u8);
                            ([note[0], note[1], oct], if in_tune { GREEN } else { CYAN })
                        } else {
                            (*b"-- ", MUTED)
                        };
                        lcd_draw_bytes(sink, 16, 188, &note_str, note_col, TOP_BG, 3);
                    }

                    const BAR_X: u16 = 100;
                    const BAR_W: u16 = 196;
                    const CENTER_X: u16 = BAR_X + BAR_W / 2 - 1;
                    let marker_x = tuner_marker_x(if has_note { state.tuner_cents } else { 0 });
                    let prev_mx = tuner_marker_x(if prev_has_note { prev.tuner_cents } else { 0 });
                    let m_col = if !has_note {
                        MUTED
                    } else if in_tune {
                        GREEN
                    } else {
                        AMBER
                    };
                    if panel_fresh {
                        lcd_draw_rect(sink, BAR_X, 196, BAR_W, 12, DIM_PILL);
                        lcd_draw_rect(sink, CENTER_X, 192, 3, 20, WHITE);
                        lcd_draw_rect(sink, marker_x, 194, 7, 16, m_col);
                    } else if marker_x != prev_mx || in_tune != was_in_tune || has_note != prev_has_note {
                        lcd_draw_rect(sink, prev_mx, 194, 7, 2, TOP_BG);
                        lcd_draw_rect(sink, prev_mx, 196, 7, 12, DIM_PILL);
                        lcd_draw_rect(sink, prev_mx, 208, 7, 2, TOP_BG);
                        if prev_mx < CENTER_X + 3 && prev_mx + 7 > CENTER_X {
                            lcd_draw_rect(sink, CENTER_X, 192, 3, 20, WHITE);
                        }
                        lcd_draw_rect(sink, marker_x, 194, 7, 16, m_col);
                    }
                    // Strobe tick ribbon above and below precision needle
                    if panel_fresh
                        || state.tuner_cents != prev.tuner_cents
                        || has_note != prev_has_note
                        || in_tune != was_in_tune
                    {
                        let strobe_shift = if has_note {
                            ((state.tuner_cents as i32 * 3) / 4).rem_euclid(14) as u16
                        } else {
                            0
                        };
                        let tick_col = if !has_note {
                            BORDER
                        } else if in_tune {
                            GREEN
                        } else {
                            CYAN
                        };
                        lcd_draw_rect(sink, BAR_X, 184, BAR_W, 4, TOP_BG);
                        lcd_draw_rect(sink, BAR_X, 215, BAR_W, 4, TOP_BG);
                        let mut sx = BAR_X + strobe_shift;
                        while sx + 6 <= BAR_X + BAR_W {
                            lcd_draw_rect(sink, sx, 184, 6, 4, tick_col);
                            lcd_draw_rect(sink, sx, 215, 6, 4, tick_col);
                            sx += 14;
                        }
                    }
                } else {
                    let meter_lvl = state.meter_level.min(100);
                    let prev_meter_lvl = prev.meter_level.min(100);
                    if panel_fresh || meter_lvl != prev_meter_lvl || state.meter_clip != prev.meter_clip {
                        draw_audio_meter_bar(sink, 
                            meter_lvl,
                            state.meter_clip,
                            panel_fresh || state.meter_clip != prev.meter_clip,
                            GREEN,
                            AMBER,
                            RED,
                            DIM_PILL,
                            TOP_BG,
                            WHITE,
                            MUTED,
                        );
                    }

                    if panel_fresh
                        || state.exp_pct != prev.exp_pct
                        || state.exp2_pct != prev.exp2_pct
                        || state.exp1_b_active != prev.exp1_b_active
                        || state.global.exp_source != prev.global.exp_source
                        || state.global.ext_jack_mode != prev.global.ext_jack_mode
                    {
                        let (exp_tag, home_pct): (&[u8; 4], u8) =
                            if state.global.exp_source == 1 && state.global.ext_jack_mode != 0 {
                                (b"EXP2", state.exp2_pct)
                            } else if state.exp1_b_active {
                                (b"E1B:", state.exp_pct)
                            } else {
                                (b"E1A:", state.exp_pct)
                            };
                        let mut exp_buf = *b"E1A:000%";
                        exp_buf[..4].copy_from_slice(exp_tag);
                        format_u16_pad(home_pct.min(100) as u16, &mut exp_buf[4..7], 3);
                        let exp_col = if state.exp1_b_active { AMBER } else { CYAN };
                        lcd_draw_bytes(sink, 198, 177, &exp_buf, exp_col, TOP_BG, 1);
                    }

                    let vol = state.global.output_vol.min(100);
                    if panel_fresh || vol != prev.global.output_vol.min(100) {
                        let mut vol_buf = *b"VOL:000%";
                        format_u16_pad(vol as u16, &mut vol_buf[4..7], 3);
                        lcd_draw_bytes(sink, 256, 177, &vol_buf, WHITE, TOP_BG, 1);
                    }

                    if panel_fresh
                        || sel != prev_sel
                        || state.selected_effect_id != prev.selected_effect_id
                        || sel_empty != prev_sel_empty
                        || preview_vals != prev.preview_vals
                    {
                        if sel_empty {
                            lcd_draw_bytes(sink, 12, 197, b"EMPTY SLOT - Hold EDIT to insert FX   ", MUTED, TOP_BG, 1);
                        } else {
                            let descs = crate::effect_param_descs(state.selected_effect_id, sel);
                            let mut p_line = [b' '; 48];
                            for k in 0..3.min(descs.len()) {
                                let base = k * 16;
                                let n = descs[k].name.as_bytes();
                                let len = n.len().min(6);
                                p_line[base..base + len].copy_from_slice(&n[..len]);
                                p_line[base + len] = b':';
                                let val = read_desc_param_val(
                                    &descs[k],
                                    state.selected_effect_id,
                                    sel,
                                    state.block_params,
                                );
                                format_param_right(
                                    &descs[k],
                                    val,
                                    sel_cat,
                                    &mut p_line[base + len + 1..base + 15],
                                );
                            }
                            lcd_draw_bytes(sink, 12, 197, &p_line, CYAN, TOP_BG, 1);
                        }
                    }

                    if panel_fresh {
                        lcd_draw_bytes(sink, 12, 219, b"PARA:Ed EDIT:On Hold:Chn", MUTED, TOP_BG, 1);
                        lcd_draw_bytes(sink, 
                            238,
                            219,
                            if state.sample_rate >= 46_000 { b"48k" } else { b"44k" },
                            MUTED,
                            TOP_BG,
                            1,
                        );
                        lcd_draw_bytes(sink, 266, 219, crate::FW_VERSION_BYTES, AMBER, TOP_BG, 1);
                    }
                    if panel_fresh
                        || state.drum_enabled != prev.drum_enabled
                        || state.drum_bpm != prev.drum_bpm
                    {
                        let mut dbuf = *b"DR:---";
                        if state.drum_enabled {
                            format_u16_pad(state.drum_bpm as u16, &mut dbuf[3..6], 3);
                        }
                        lcd_draw_bytes(sink, 
                            158,
                            219,
                            &dbuf,
                            if state.drum_enabled { GREEN } else { EMPTY_COL },
                            TOP_BG,
                            1,
                        );
                    }
                    if panel_fresh
                        || state.midi_learn_active != prev.midi_learn_active
                        || state.global.footswitch_mode != prev.global.footswitch_mode
                        || state.clock_bpm != prev.clock_bpm
                    {
                        let (badge, bfg, bbg) = if state.midi_learn_active {
                            (*b"LEARN!", BG, AMBER)
                        } else if state.global.footswitch_mode == 1 {
                            (*b"[STMP]", GREEN, TOP_BG)
                        } else if state.global.footswitch_mode == 2 {
                            (*b"[SCEN]", CYAN, TOP_BG)
                        } else if state.global.footswitch_mode == 3 {
                            (*b"[HYBR]", AMBER, TOP_BG)
                        } else if state.clock_bpm >= 40 {
                            let mut cb = *b"CK:000";
                            format_u16_pad(state.clock_bpm.min(999), &mut cb[3..6], 3);
                            (cb, CYAN, TOP_BG)
                        } else {
                            (*b"[PTCH]", MUTED, TOP_BG)
                        };
                        lcd_draw_bytes(sink, 198, 219, &badge, bfg, bbg, 1);
                    }
                }
            }
            UiPage::BlockParams => {
                let prev_sel = (prev.selected_block as usize).min(11);
                let prev_sel_cat = (prev.block_categories[prev_sel] as usize).min(CATEGORY_COUNT - 1);
                let sel_empty = ((state.empty_mask >> sel) & 1) != 0;
                let prev_sel_empty = ((prev.empty_mask >> prev_sel) & 1) != 0;
                let sel_on = !sel_empty && ((state.active_mask >> sel) & 1) != 0;
                let prev_sel_on = !prev_sel_empty && ((prev.active_mask >> prev_sel) & 1) != 0;
                let sel_route = state.block_routes[sel].min(2);
                let prev_sel_route = prev.block_routes[prev_sel].min(2);
                let sel_is_mix = !sel_empty && ((state.amp_mix_mask >> sel) & 1) != 0;
                let block_col = if sel_empty {
                    EMPTY_COL
                } else if sel_is_mix {
                    AMP_MIX_COL
                } else {
                    BLOCK_COLORS[sel_cat]
                };

                let descs = crate::effect_param_descs(state.selected_effect_id, sel);
                let count = descs.len();
                let cursor = (state.param_cursor as usize).min(count.saturating_sub(1));
                let visible = 5usize;
                let max_scroll = count.saturating_sub(visible);
                let scroll = (state.param_scroll as usize).min(max_scroll);

                let prev_count = crate::effect_param_descs(prev.selected_effect_id, prev_sel).len();
                let prev_cursor = (prev.param_cursor as usize).min(prev_count.saturating_sub(1));
                let prev_scroll = (prev.param_scroll as usize).min(prev_count.saturating_sub(visible));

                if redraw_all {
                    lcd_draw_rect(sink, 8, 32, 304, 30, CARD_BG);
                    draw_box_outline(sink, 8, 32, 304, 30, 1, BORDER);
                }
                if redraw_all
                    || sel != prev_sel
                    || sel_cat != prev_sel_cat
                    || sel_empty != prev_sel_empty
                    || state.selected_effect_id != prev.selected_effect_id
                    || *state.selected_model_label != prev.selected_model_label
                {
                    lcd_draw_rect(sink, 8, 32, 4, 30, block_col);
                    let icon_idx = if sel_empty { CATEGORY_COUNT } else if sel_is_mix { 12 } else { sel_cat };
                    lcd_draw_icon_16x12(sink, 16, 41, &BLOCK_ICONS_16X12[icon_idx], block_col, CARD_BG);
                    if sel_empty {
                        lcd_draw_bytes(sink, 38, 40, b"Empty Slot    ", MUTED, CARD_BG, 2);
                    } else {
                        let lbl_str = crate::decode_cstr(state.selected_model_label).trim();
                        let fallback = crate::model_name(
                            sel_cat,
                            crate::effect_model_from_id(state.selected_effect_id, sel),
                        ).1;
                        let full_name = if !lbl_str.is_empty() { lbl_str } else { fallback };
                        let mut m_buf = [b' '; 14];
                        copy_label(&mut m_buf, full_name.as_bytes());
                        lcd_draw_bytes(sink, 38, 40, &m_buf, WHITE, CARD_BG, 2);
                    }
                }
                if redraw_all
                    || sel != prev_sel
                    || sel_on != prev_sel_on
                    || sel_route != prev_sel_route
                    || sel_empty != prev_sel_empty
                {
                    if sel_empty {
                        lcd_draw_bytes(sink, 212, 43, b"[EMPTY]     ", MUTED, CARD_BG, 1);
                    } else {
                        let mut st = *b"[ON ] L+R ";
                        if !sel_on {
                            st[1..4].copy_from_slice(b"BYP");
                        }
                        st[6..9].copy_from_slice(if sel_cat == CAT_USB_FX_LOOP { b"L+R" } else { route_badge_3(sel_route) });
                        lcd_draw_bytes(sink, 212, 43, &st, if sel_on { GREEN } else { AMBER }, CARD_BG, 1);
                    }
                }
                if redraw_all || cursor != prev_cursor || count != prev_count || state.param_editing != prev.param_editing {
                    let mut cbuf = *b"01/01";
                    if count == 0 {
                        cbuf.copy_from_slice(b"--/--");
                    } else {
                        format_u16_pad((cursor + 1) as u16, &mut cbuf[0..2], 2);
                        format_u16_pad(count as u16, &mut cbuf[3..5], 2);
                    }
                    lcd_draw_bytes(sink, 
                        276,
                        43,
                        &cbuf,
                        if state.param_editing { AMBER } else { MUTED },
                        CARD_BG,
                        1,
                    );
                }

                let effect_changed = !redraw_all
                    && (sel != prev_sel
                        || sel_cat != prev_sel_cat
                        || state.selected_effect_id != prev.selected_effect_id
                        || sel_empty != prev_sel_empty);
                if effect_changed {
                    lcd_draw_rect(sink, 8, 68, 304, 166, BG);
                }

                let eq_model_idx = crate::effect_model_from_id(state.selected_effect_id, sel);
                let eq_model = crate::EqModel::from_usize(eq_model_idx);
                let is_geq7 = sel_cat == crate::CAT_EQ
                    && matches!(
                        eq_model,
                        crate::EqModel::Gtr7Band | crate::EqModel::Bass7Band
                    );
                let is_dynamics = crate::is_dynamics_effect(state.selected_effect_id, sel);
                let cab_ir_val = state.block_params[crate::CAB_IR_SLOT_PARAM_IDX];
                let prev_cab_ir_val = prev.block_params[crate::CAB_IR_SLOT_PARAM_IDX];
                let cab_ir_toggled = sel_cat == 6
                    && ((cab_ir_val >= 0.5) != (prev_cab_ir_val >= 0.5));
                let is_dual_mic_cab = sel_cat == 6 && cab_ir_val < 0.5;
                let nam_pwr_val = state.block_params[crate::NAM_PWR_AMP_PARAM_IDX];
                let prev_nam_pwr_val = prev.block_params[crate::NAM_PWR_AMP_PARAM_IDX];
                let nam_pwr_toggled = sel_cat == 3
                    && ((nam_pwr_val >= 0.5) != (prev_nam_pwr_val >= 0.5));
                if !sel_empty && sel_cat == CAT_USB_FX_LOOP {
                    if redraw_all
                        || effect_changed
                        || sel_on != prev_sel_on
                        || state.global.usb_mode != prev.global.usb_mode
                        || state.usb_loop_status != prev.usb_loop_status
                    {
                        let (label, color): (&[u8], u16) = if state.global.usb_mode != USB_MODE_FX_LOOP {
                            (b"Set USB Mode: FX Loop", AMBER)
                        } else if !sel_on {
                            (b"Bypassed", MUTED)
                        } else {
                            match state.usb_loop_status {
                                2 => (b"Ready", GREEN),
                                3 => (b"Return lost", AMBER),
                                4 => (b"Needs High Speed / 48 kHz", AMBER),
                                _ => (b"Waiting for return", MUTED),
                            }
                        };
                        lcd_draw_rect(sink, 8, 68, 304, 12, BG);
                        lcd_draw_bytes(sink, 16, 71, b"USB AUDIO:", MUTED, BG, 1);
                        lcd_draw_bytes(sink, 88, 71, label, color, BG, 1);
                    }
                    if redraw_all || effect_changed || state.usb_loop_diag != prev.usb_loop_diag {
                        let mut diag = *b"Underruns:00000  Dropped:00000";
                        format_u16_pad(
                            state.usb_loop_diag.0.min(u16::MAX as u32) as u16,
                            &mut diag[10..15],
                            5,
                        );
                        format_u16_pad(
                            state.usb_loop_diag.1.min(u16::MAX as u32) as u16,
                            &mut diag[25..30],
                            5,
                        );
                        lcd_draw_bytes(sink, 16, 225, &diag, MUTED, BG, 1);
                    }
                    use crate::ext_host::{HostView, Notice};
                    let host = &state.ext_host;
                    let redraw_host = redraw_all
                        || effect_changed
                        || (HostView { load_pct: prev.ext_host.load_pct, ..*host }) != prev.ext_host
                        || state.ext_host_cursor != prev.ext_host_cursor;
                    if redraw_host {
                        lcd_draw_rect(sink, 8, 81, 304, 138, BG);
                        if !host.online {
                            lcd_draw_bytes(sink, 16, 93, b"EXT HOST: Waiting for USB MIDI bridge", MUTED, BG, 1);
                            lcd_draw_bytes(sink, 16, 108, b"Audio loop also works without a bridge", MUTED, BG, 1);
                        } else {
                            lcd_draw_bytes(sink, 16, 86, b"ACTIVE:", GREEN, BG, 1);
                            lcd_draw_bytes(sink, 64, 86, &host.active, WHITE, BG, 1);
                            let model_bg = if state.ext_host_cursor == 0 { ROW_SEL_BG } else { CARD_BG };
                            lcd_draw_rect(sink, 12, 100, 296, 16, model_bg);
                            lcd_draw_bytes(sink, 16, 104, b"MODEL", AMBER, model_bg, 1);
                            let selected: &[u8] = if host.model_count == 0 { b"No models found" } else { &host.selected };
                            lcd_draw_bytes(sink, 64, 104, selected, WHITE, model_bg, 1);
                            if host.model_count != 0 {
                                let mut page = *b"00000/00000";
                                format_u16_pad(host.cursor + 1, &mut page[..5], 5);
                                format_u16_pad(host.model_count, &mut page[6..], 5);
                                lcd_draw_bytes(sink, 234, 104, &page, MUTED, model_bg, 1);
                            }
                            let mut y = 118;
                            for (i, control) in host.controls.iter().enumerate() {
                                if control.value > 100 {
                                    continue;
                                }
                                let row_bg = if usize::from(state.ext_host_cursor) == i + 1 { ROW_SEL_BG } else { CARD_BG };
                                lcd_draw_rect(sink, 12, y, 296, 14, row_bg);
                                lcd_draw_bytes(sink, 16, y + 3, &control.label, WHITE, row_bg, 1);
                                lcd_draw_bytes(sink, 256, y + 3, &fmt_pct_8(control.value), AMBER, row_bg, 1);
                                y += 15;
                            }
                            let hint: &[u8] = match host.notice {
                                Notice::None => b"PARA select | K1 adjust | PARA push load",
                                Notice::Loading => b"Loading model...",
                                Notice::LoadFailed => b"Host could not load model",
                                Notice::LoadUnconfirmed => b"Host did not confirm load; check bridge",
                                Notice::ControlFailed => b"Host did not apply control",
                            };
                            lcd_draw_bytes(sink, 16, 204, hint, MUTED, BG, 1);
                        }
                    }
                    if host.online && (redraw_host || host.load_pct != prev.ext_host.load_pct) {
                        if host.load_pct <= 100 {
                            let mut load = *b"DSP:000%";
                            format_u16_pad(u16::from(host.load_pct), &mut load[4..7], 3);
                            lcd_draw_bytes(sink, 252, 86, &load, MUTED, BG, 1);
                        } else if !redraw_host {
                            lcd_draw_rect(sink, 252, 86, 48, 8, BG);
                        }
                    }
                } else if sel_empty || count == 0 {
                    if redraw_all || effect_changed {
                        lcd_draw_bytes(sink, 100, 124, b"EMPTY SLOT", MUTED, BG, 2);
                        lcd_draw_bytes(sink, 88, 150, b"Hold EDIT to assign FX", MUTED, BG, 1);
                    }
                } else if is_geq7 {
                    // 7-band vertical graphic EQ sliders (`y = 66..126`) + 3 parameter rows (`y = 132..228`)
                    let geq_changed = redraw_all
                        || effect_changed
                        || cursor != prev_cursor
                        || state.param_editing != prev.param_editing
                        || (0..8).any(|i| {
                            state.block_params[i].to_bits() != prev.block_params[i].to_bits()
                        });
                    if geq_changed {
                        const GTR_BAND_TAGS: [&[u8; 3]; 7] = [b"100", b"200", b"400", b"800", b"1k6", b"3k2", b"6k4"];
                        const BASS_BAND_TAGS: [&[u8; 3]; 7] = [b" 50", b"120", b"400", b"500", b"800", b"4k5", b"10k"];
                        let tags = if eq_model == crate::EqModel::Bass7Band {
                            &BASS_BAND_TAGS
                        } else {
                            &GTR_BAND_TAGS
                        };
                        lcd_draw_rect(sink, 8, 66, 304, 60, CARD_BG);
                        draw_box_outline(sink, 8, 66, 304, 60, 1, BORDER);
                        lcd_draw_rect(sink, 14, 92, 260, 1, BORDER);
                        for b in 0..7usize {
                            let sx = 16 + (b as u16) * 37;
                            let g = state.block_params[b].clamp(-15.0, 15.0);
                            let is_sel = cursor == b;
                            lcd_draw_rect(sink, sx + 13, 72, 4, 40, DIM_PILL);
                            let cap_y = ((90.0 - (g / 15.0) * 18.0) as i32).clamp(72, 108) as u16;
                            let cap_col = if is_sel && state.param_editing {
                                AMBER
                            } else if is_sel {
                                WHITE
                            } else {
                                CYAN
                            };
                            lcd_draw_rect(sink, sx + 9, cap_y, 12, 4, cap_col);
                            lcd_draw_bytes(sink, sx + 6, 115, tags[b], if is_sel { AMBER } else { MUTED }, CARD_BG, 1);
                        }
                        let lvl = state.block_params[7].clamp(-15.0, 15.0);
                        let lvl_y = ((90.0 - (lvl / 15.0) * 18.0) as i32).clamp(72, 108) as u16;
                        lcd_draw_rect(sink, 287, 72, 4, 40, DIM_PILL);
                        lcd_draw_rect(sink, 283, lvl_y, 12, 4, if cursor == 7 { WHITE } else { GREEN });
                        lcd_draw_bytes(sink, 279, 115, b"LVL", if cursor == 7 { AMBER } else { MUTED }, CARD_BG, 1);
                    }
                    let row_vis = 3usize;
                    let geq_scroll = cursor.saturating_sub(row_vis - 1).min(count.saturating_sub(row_vis));
                    for row in 0..row_vis {
                        let y = 132 + (row as u16) * 33;
                        let idx = geq_scroll + row;
                        if idx >= count {
                            lcd_draw_rect(sink, 8, y, 304, 30, BG);
                            continue;
                        }
                        let d = descs[idx];
                        let is_cur = idx == cursor;
                        let row_bg = if is_cur && state.param_editing {
                            EDIT_BG
                        } else if is_cur {
                            ROW_SEL_BG
                        } else {
                            CARD_BG
                        };
                        lcd_draw_rect(sink, 8, y, 304, 30, row_bg);
                        if is_cur {
                            draw_box_outline(sink, 8, y, 304, 30, 1, if state.param_editing { AMBER } else { WHITE });
                        }
                        let mut lbl = [b' '; 9];
                        copy_label(&mut lbl, d.name.as_bytes());
                        lcd_draw_bytes(sink, 18, y + 8, &lbl, WHITE, row_bg, 2);
                        let val = read_desc_param_val(
                            &d,
                            state.selected_effect_id,
                            sel,
                            state.block_params,
                        );
                        let mut vbuf = [b' '; 10];
                        format_param_right(&d, val, sel_cat, &mut vbuf);
                        lcd_draw_bytes(sink, 
                            184,
                            y + 8,
                            &vbuf,
                            if state.param_editing && is_cur { AMBER } else if is_cur { WHITE } else { CYAN },
                            row_bg,
                            2,
                        );
                    }
                } else {
                    let is_peq_block = sel_cat == crate::CAT_EQ
                        && eq_model == crate::EqModel::Para5Band;
                    if is_dynamics
                        && (redraw_all || effect_changed || cur_snap.gr_db_x10 != prev.gr_db_x10)
                    {
                        // Live Gain Reduction meter (active ONLY on dynamics Edit Screen)
                        lcd_draw_rect(sink, 8, 66, 304, 22, CARD_BG);
                        draw_box_outline(sink, 8, 66, 304, 22, 1, BORDER);
                        lcd_draw_bytes(sink, 14, 73, b"GR", AMBER, CARD_BG, 1);
                        // 184px right-to-left reduction bar (0..-30.0 dB)
                        let gr = cur_snap.gr_db_x10.min(300);
                        let fill = ((gr as u32 * 184) / 300) as u16;
                        let empty = 184u16.saturating_sub(fill);
                        if empty > 0 {
                            lcd_draw_rect(sink, 34, 72, empty, 10, DIM_PILL);
                        }
                        if fill > 0 {
                            let bar_col = if gr >= 180 { RED } else { AMBER };
                            lcd_draw_rect(sink, 34 + empty, 72, fill, 10, bar_col);
                        }
                        let mut gbuf = *b" -0.0dB";
                        let whole = gr / 10;
                        let tenths = gr % 10;
                        if whole >= 10 {
                            gbuf[0] = b'-';
                            gbuf[1] = b'0' + (whole / 10) as u8;
                            gbuf[2] = b'0' + (whole % 10) as u8;
                        } else {
                            gbuf[0] = b' ';
                            gbuf[1] = if gr > 0 { b'-' } else { b' ' };
                            gbuf[2] = b'0' + whole as u8;
                        }
                        gbuf[3] = b'.';
                        gbuf[4] = b'0' + tenths as u8;
                        lcd_draw_bytes(sink, 224, 73, &gbuf, if gr > 0 { AMBER } else { MUTED }, CARD_BG, 1);
                    } else if is_peq_block {
                        let peq_changed = redraw_all
                            || effect_changed
                            || sel_on != prev_sel_on
                            || cursor != prev_cursor
                            || (0..crate::MAX_SLOT_PARAMS).any(|i| {
                                state.block_params[i].to_bits() != prev.block_params[i].to_bits()
                            });
                        if peq_changed {
                            draw_mini_peq5_curve(sink, 
                                8,
                                66,
                                304,
                                60,
                                sel_on,
                                state.block_params,
                                CARD_BG,
                                BORDER,
                                block_col,
                                MUTED,
                            );
                            let active_band = match descs.get(cursor).map(|d| d.param_idx) {
                                Some(1..=3) => Some(0usize),
                                Some(4..=6) => Some(1usize),
                                Some(7..=9) => Some(2usize),
                                Some(10..=12) => Some(3usize),
                                Some(13..=15) => Some(4usize),
                                _ => None,
                            };
                            const BAND_COLS: [u16; 5] = [
                                rgb565(232, 197, 71),
                                rgb565(67, 209, 88),
                                rgb565(41, 182, 246),
                                rgb565(171, 71, 188),
                                rgb565(255, 112, 67),
                            ];
                            let mut dots: [(f32, f32); 5] = [
                                (100.0, 0.0),
                                (320.0, 0.0),
                                (1000.0, 0.0),
                                (3200.0, 0.0),
                                (8000.0, 0.0),
                            ];
                            for b_idx in 0..5 {
                                let fi = 1 + b_idx * 3;
                                let gi = 2 + b_idx * 3;
                                let fhz = state.block_params[fi];
                                let gdb = state.block_params[gi];
                                if fhz.is_finite() {
                                    dots[b_idx].0 = fhz;
                                }
                                if gdb.is_finite() {
                                    dots[b_idx].1 = gdb;
                                }
                            }
                            for (b_idx, &(fhz, gdb)) in dots.iter().enumerate() {
                                let ratio = (fhz.clamp(20.0, 20000.0) / 20.0).max(1.0);
                                let bits = ratio.to_bits();
                                let e = ((bits >> 23) as i32 - 127) as f32;
                                let m = f32::from_bits((bits & 0x007F_FFFF) | 0x3F80_0000) - 1.0;
                                let log2_r = e + m * (core::f32::consts::LOG2_E - 0.5 * m);
                                let t = (log2_r / 9.965_784).clamp(0.0, 1.0);
                                let bx: u16 = 10 + (t * 299.0) as u16;
                                let db = gdb.clamp(-15.0, 15.0);
                                let by: u16 = (96.0 - (db / 15.0) * 28.0).clamp(68.0, 122.0) as u16;
                                let is_act = active_band == Some(b_idx);
                                if is_act {
                                    lcd_draw_rect(sink, 
                                        bx.saturating_sub(3),
                                        by.saturating_sub(3),
                                        7,
                                        7,
                                        AMBER,
                                    );
                                    draw_box_outline(sink, 
                                        bx.saturating_sub(3),
                                        by.saturating_sub(3),
                                        7,
                                        7,
                                        1,
                                        WHITE,
                                    );
                                } else {
                                    lcd_draw_rect(sink, 
                                        bx.saturating_sub(1),
                                        by.saturating_sub(1),
                                        3,
                                        3,
                                        BAND_COLS[b_idx],
                                    );
                                }
                            }
                        }
                    } else if is_dual_mic_cab {
                        let cab_gfx_changed = redraw_all
                            || effect_changed
                            || cab_ir_toggled
                            || (4..=crate::CAB_MODE_PARAM_IDX).any(|i| {
                                state.block_params[i].to_bits() != prev.block_params[i].to_bits()
                            });
                        if cab_gfx_changed {
                            draw_mini_dual_mic_cab_cone(sink, 
                                state.block_params,
                                CARD_BG,
                                BORDER,
                                MUTED,
                                WHITE,
                                CYAN,
                                AMBER,
                                EMPTY_COL,
                            );
                        }
                    }

                    let use_3row = is_peq_block || is_dual_mic_cab;
                    let row_vis = if is_dynamics {
                        4usize
                    } else if use_3row {
                        3usize
                    } else {
                        visible
                    };
                    let row_y0 = if is_dynamics {
                        94u16
                    } else if use_3row {
                        132u16
                    } else {
                        68u16
                    };
                    let row_stride = if is_dynamics {
                        34u16
                    } else if use_3row {
                        33u16
                    } else {
                        33u16
                    };
                    let eff_scroll = if is_dynamics || use_3row {
                        cursor.saturating_sub(row_vis - 1).min(count.saturating_sub(row_vis))
                    } else {
                        scroll
                    };
                    let prev_eff_scroll = if is_dynamics || use_3row {
                        prev_cursor.saturating_sub(row_vis - 1).min(prev_count.saturating_sub(row_vis))
                    } else {
                        prev_scroll
                    };

                    for row in 0..row_vis {
                        let y = row_y0 + (row as u16) * row_stride;
                        let idx = eff_scroll + row;
                        let prev_idx = prev_eff_scroll + row;
                        if idx >= count {
                            if redraw_all || effect_changed || prev_idx < prev_count {
                                lcd_draw_rect(sink, 8, y, 304, 30, BG);
                            }
                            continue;
                        }
                        let d = descs[idx];
                        let is_disabled = crate::is_cab_param_disabled_for_ir(
                            sel_cat,
                            d.param_idx,
                            cab_ir_val,
                        ) || crate::is_nam_power_param_disabled(
                            sel_cat,
                            d.param_idx,
                            nam_pwr_val,
                        );
                        let is_cur = idx == cursor && !is_disabled;
                        let was_cur = !redraw_all && !effect_changed && idx == prev_cursor;
                        let row_bg = if is_disabled {
                            BG
                        } else if is_cur && state.param_editing {
                            EDIT_BG
                        } else if is_cur {
                            ROW_SEL_BG
                        } else {
                            CARD_BG
                        };

                        let row_bg_changed = redraw_all
                            || effect_changed
                            || cab_ir_toggled
                            || nam_pwr_toggled
                            || eff_scroll != prev_eff_scroll
                            || prev_idx >= prev_count
                            || (is_cur != was_cur)
                            || ((is_cur || was_cur) && state.param_editing != prev.param_editing);

                        if row_bg_changed {
                            lcd_draw_rect(sink, 8, y, 304, 30, row_bg);
                            if is_disabled {
                                draw_box_outline(sink, 8, y, 304, 30, 1, DIM_PILL);
                            } else if is_cur {
                                draw_box_outline(sink, 
                                    8,
                                    y,
                                    304,
                                    30,
                                    1,
                                    if state.param_editing { AMBER } else { WHITE },
                                );
                            }
                            if row < 3 && !is_disabled {
                                let ktag = [b'K', b'1' + (row as u8)];
                                lcd_draw_bytes(sink, 14, y + 11, &ktag, AMBER, row_bg, 1);
                            }
                            let mut lbl = [b' '; 9];
                            copy_label(&mut lbl, d.name.as_bytes());
                            lcd_draw_bytes(sink, 
                                36,
                                y + 8,
                                &lbl,
                                if is_disabled { MUTED } else { WHITE },
                                row_bg,
                                2,
                            );
                        }

                        let val = read_desc_param_val(
                            &d,
                            state.selected_effect_id,
                            sel,
                            state.block_params,
                        );
                        let prev_val = read_desc_param_val(
                            &d,
                            prev.selected_effect_id,
                            prev_sel,
                            &prev.block_params,
                        );
                        if row_bg_changed || val.to_bits() != prev_val.to_bits() {
                            if is_disabled {
                                lcd_draw_bytes(sink, 176, y + 8, b"N/A (IR)", MUTED, row_bg, 2);
                            } else if is_discrete_param_unit(d.unit) {
                                // Discrete hardware toggle/selector: render crisp Studio pill badge
                                let mut vbuf = [b' '; 11];
                                format_param_right(&d, val, sel_cat, &mut vbuf);
                                let pill_bg = if state.param_editing && is_cur {
                                    EDIT_BG
                                } else {
                                    DIM_PILL
                                };
                                let pill_border = if state.param_editing && is_cur {
                                    AMBER
                                } else if is_cur {
                                    CYAN
                                } else {
                                    block_col
                                };
                                lcd_draw_rect(sink, 152, y + 4, 154, 22, pill_bg);
                                draw_box_outline(sink, 152, y + 4, 154, 22, 1, pill_border);
                                lcd_draw_bytes(sink, 
                                    160,
                                    y + 8,
                                    &vbuf,
                                    if state.param_editing && is_cur { AMBER } else { WHITE },
                                    pill_bg,
                                    2,
                                );
                            } else {
                                let mut vbuf = [b' '; 7];
                                format_param_right(&d, val, sel_cat, &mut vbuf);
                                lcd_draw_bytes(sink, 
                                    150,
                                    y + 8,
                                    &vbuf,
                                    if state.param_editing && is_cur { AMBER } else if is_cur { WHITE } else { CYAN },
                                    row_bg,
                                    2,
                                );

                                let pct = (crate::param_to_norm(&d, val) * 62.0) as u16;
                                draw_h_bar(sink, 
                                    242,
                                    y + 11,
                                    62,
                                    8,
                                    pct,
                                    if state.param_editing && is_cur { AMBER } else { block_col },
                                    DIM_PILL,
                                );
                            }
                        }
                    }
                }
            }
            UiPage::EditChain => {
                let prev_sel = (prev.selected_block as usize).min(11);
                let prev_sel_cat = (prev.block_categories[prev_sel] as usize).min(CATEGORY_COUNT - 1);
                let prev_sel_route = prev.block_routes[prev_sel].min(2);
                let sel_empty = ((state.empty_mask >> sel) & 1) != 0;
                let prev_sel_empty = ((prev.empty_mask >> prev_sel) & 1) != 0;
                let sel_on = !sel_empty && ((state.active_mask >> sel) & 1) != 0;
                let prev_sel_on = !prev_sel_empty && ((prev.active_mask >> prev_sel) & 1) != 0;
                let sel_route = state.block_routes[sel].min(2);
                let sel_pos = state.order.iter().position(|&s| (s as usize).min(11) == sel).unwrap_or(0);
                let prev_pos = prev.order.iter().position(|&s| (s as usize).min(11) == prev_sel).unwrap_or(0);
                let sel_is_mix = !sel_empty && ((state.amp_mix_mask >> sel) & 1) != 0;
                let sel_accent = if sel_empty {
                    EMPTY_COL
                } else if sel_is_mix {
                    AMP_MIX_COL
                } else {
                    BLOCK_COLORS[sel_cat]
                };

                if redraw_all {
                    lcd_draw_rect(sink, 8, 32, 304, 22, CARD_BG);
                    lcd_draw_bytes(sink, 14, 39, b"PARA:Sel  Push/EDIT:On  BACK:Exit", MUTED, CARD_BG, 1);
                    lcd_draw_rect(sink, 8, 138, 304, 94, CARD_BG);
                    draw_box_outline(sink, 8, 138, 304, 94, 1, BORDER);
                }

                // 12 chain icon tiles in `state.order` (y=60..130)
                for pos in 0..12usize {
                    let col = (pos % 6) as u16;
                    let row = (pos / 6) as u16;
                    let bx = 16 + col * 49;
                    let by = 60 + row * 36;

                    let slot = (state.order[pos] as usize).min(11);
                    let cat = (state.block_categories[slot] as usize).min(CATEGORY_COUNT - 1);
                    let route = state.block_routes[slot].min(2);
                    let is_empty = ((state.empty_mask >> slot) & 1) != 0;
                    let is_mix = !is_empty && ((state.amp_mix_mask >> slot) & 1) != 0;
                    let on = !is_empty && ((state.active_mask >> slot) & 1) != 0;
                    let is_sel = slot == sel;

                    let p_slot = (prev.order[pos] as usize).min(11);
                    let p_cat = (prev.block_categories[p_slot] as usize).min(CATEGORY_COUNT - 1);
                    let p_route = prev.block_routes[p_slot].min(2);
                    let was_empty = ((prev.empty_mask >> p_slot) & 1) != 0;
                    let was_mix = !was_empty && ((prev.amp_mix_mask >> p_slot) & 1) != 0;
                    let was_on = !was_empty && ((prev.active_mask >> p_slot) & 1) != 0;
                    let was_sel = p_slot == prev_sel;

                    let pill_changed = redraw_all
                        || slot != p_slot
                        || cat != p_cat
                        || route != p_route
                        || on != was_on
                        || is_empty != was_empty
                        || is_mix != was_mix;
                    if pill_changed {
                        if is_empty {
                            lcd_draw_rect(sink, bx, by, 44, 30, BG);
                            draw_box_outline(sink, bx, by, 44, 30, 1, EMPTY_COL);
                            lcd_draw_bytes(sink, bx + 13, by + 11, b"---", EMPTY_COL, BG, 1);
                        } else {
                            let base_col = if is_mix { AMP_MIX_COL } else { BLOCK_COLORS[cat] };
                            let col_fg = if on { base_col } else { dim_rgb565(base_col) };
                            let tbg = if on { TILE_BG } else { TILE_BYP_BG };
                            lcd_draw_rect(sink, bx, by, 44, 30, tbg);
                            draw_box_outline(sink, bx, by, 44, 30, 1, col_fg);
                            lcd_draw_rect(sink, bx + 1, by + 1, 42, 2, col_fg);
                            let icon_idx = if is_mix { 12 } else { cat };
                            lcd_draw_icon_16x12(sink, bx + 14, by + 5, &BLOCK_ICONS_16X12[icon_idx], col_fg, tbg);
                            let tag = if is_mix { b"MIX" } else { BLOCK_NAMES[cat] };
                            lcd_draw_bytes(sink, bx + 13, by + 19, tag, if on { WHITE } else { MUTED }, tbg, 1);
                            if route == 1 {
                                lcd_draw_rect(sink, bx + 2, by + 27, 18, 2, CYAN);
                            } else if route == 2 {
                                lcd_draw_rect(sink, bx + 24, by + 27, 18, 2, AMBER);
                            }
                        }
                    }
                    if redraw_all || pill_changed || is_sel != was_sel {
                        draw_box_outline(sink, bx - 2, by - 2, 48, 34, 2, if is_sel { WHITE } else { BG });
                        if col > 0 {
                            lcd_draw_rect(sink, bx - 5, by + 14, 3, 2, WIRE);
                        }
                    }
                }

                if redraw_all
                    || sel != prev_sel
                    || sel_cat != prev_sel_cat
                    || sel_on != prev_sel_on
                    || sel_pos != prev_pos
                    || sel_empty != prev_sel_empty
                {
                    let icon_idx = if sel_empty { CATEGORY_COUNT } else if sel_is_mix { 12 } else { sel_cat };
                    lcd_draw_icon_16x12(sink, 16, 146, &BLOCK_ICONS_16X12[icon_idx], sel_accent, CARD_BG);
                    let mut hdr = *b"POS:01/12  SLOT:01  [ON ]  ";
                    format_u16_pad((sel_pos + 1) as u16, &mut hdr[4..6], 2);
                    format_u16_pad((sel + 1) as u16, &mut hdr[16..18], 2);
                    if sel_empty {
                        hdr[20..27].copy_from_slice(b"[EMPTY]");
                    } else if !sel_on {
                        hdr[21..24].copy_from_slice(b"OFF");
                    }
                    let hdr_col = if sel_empty { MUTED } else if sel_on { GREEN } else { AMBER };
                    lcd_draw_bytes(sink, 42, 148, &hdr, hdr_col, CARD_BG, 1);
                }
                if redraw_all || sel_pos != prev_pos {
                    let mut ord_line = *b"K1 ORDER : Pos 01/12 (Swap L/R)   ";
                    format_u16_pad((sel_pos + 1) as u16, &mut ord_line[15..17], 2);
                    lcd_draw_bytes(sink, 18, 174, &ord_line, WHITE, CARD_BG, 1);
                }
                if redraw_all || sel != prev_sel || sel_cat != prev_sel_cat || sel_empty != prev_sel_empty {
                    if sel_empty {
                        lcd_draw_bytes(sink, 18, 192, b"K2 TYPE  : EMPTY (None - 0% DSP)  ", MUTED, CARD_BG, 1);
                    } else {
                        let mut typ_line = *b"K2 TYPE  : NAM  (Stack Any Type)  ";
                        typ_line[11..14].copy_from_slice(if sel_is_mix { b"MIX" } else { BLOCK_NAMES[sel_cat] });
                        lcd_draw_bytes(sink, 18, 192, &typ_line, CYAN, CARD_BG, 1);
                    }
                }
                if redraw_all || sel != prev_sel || sel_route != prev_sel_route {
                    let r_desc: &[u8; 22] = match sel_route {
                        1 => b"L Only  (Left Out)    ",
                        2 => b"R Only  (Right Out)   ",
                        _ => b"L+R     (Stereo/Both) ",
                    };
                    let mut rt_line = *b"K3 ROUTE : L+R     (Stereo/Both)  ";
                    rt_line[11..33].copy_from_slice(r_desc);
                    lcd_draw_bytes(sink, 
                        18,
                        210,
                        &rt_line,
                        match sel_route {
                            1 => CYAN,
                            2 => AMBER,
                            _ => GREEN,
                        },
                        CARD_BG,
                        1,
                    );
                }
            }
            UiPage::GlobalMenu => {
                let g = state.global;
                match state.global_subpage {
                    None => {
                        // 2x3 Category Tile Grid (`320x240`, body `y=27..239`).
                        let sel = (state.global_cursor as usize).min(GLOBAL_CATEGORY_COUNT - 1);
                        let prev_sel = (prev.global_cursor as usize).min(GLOBAL_CATEGORY_COUNT - 1);
                        for cat in 0..GLOBAL_CATEGORY_COUNT {
                            let is_cur = cat == sel;
                            let was_cur = !redraw_all && cat == prev_sel;
                            let data_dirty = match cat {
                                0 => g.output_vol != prev.global.output_vol || g.eq_enabled != prev.global.eq_enabled,
                                1 => g.input_level_db != prev.global.input_level_db,
                                2 => g.midi_channel != prev.global.midi_channel,
                                3 => g.cpu_mode != prev.global.cpu_mode,
                                5 => g.lcd_brightness != prev.global.lcd_brightness || state.bt_active != prev.bt_active,
                                _ => false,
                            };
                            if !(redraw_all || is_cur != was_cur || data_dirty) {
                                continue;
                            }
                            let col_i = (cat % 3) as u16;
                            let row_i = (cat / 3) as u16;
                            let tx = 8 + col_i * 104; // 96w + 8 gap
                            let ty = 36 + row_i * 92; // 84h + 8 gap
                            let tw = 96u16;
                            let th = 84u16;
                            let accent = GLOBAL_TILE_ACCENTS[cat];
                            let bg = if is_cur { ROW_SEL_BG } else { CARD_BG };

                            lcd_draw_rect(sink, tx, ty, tw, th, bg);
                            if is_cur {
                                draw_box_outline(sink, tx, ty, tw, th, 2, accent);
                            } else {
                                draw_box_outline(sink, tx, ty, tw, th, 1, BORDER);
                            }
                            // Top accent strip
                            lcd_draw_rect(sink, tx + 3, ty + 3, tw - 6, 3, accent);

                            // Small item-count badge in top-right corner (handles 1- or 2-digit counts)
                            let n_items = global_category_items(cat as u8).len() as u8;
                            let cnt_col = if is_cur { accent } else { EMPTY_COL };
                            if n_items >= 10 {
                                let pair = [b'0' + (n_items / 10), b'0' + (n_items % 10)];
                                lcd_draw_bytes(sink, tx + tw - 18, ty + 9, &pair, cnt_col, bg, 1);
                            } else {
                                sink.draw_char(tx + tw - 12, ty + 9, b'0' + n_items, cnt_col, bg, 1);
                            }

                            // Centered 32x24 (2x) flash-resident bitmap icon
                            draw_icon_16x12_2x(
                                sink,
                                tx + 32,
                                ty + 15,
                                &GLOBAL_TILE_ICONS[cat],
                                if is_cur { accent } else { WHITE },
                            );

                            // Centered category label (scale 1, max 8 chars = 48px inside 96px)
                            let label = GLOBAL_TILE_LABELS[cat];
                            let lx = tx + (tw.saturating_sub((label.len() as u16) * 6)) / 2;
                            lcd_draw_bytes(sink, lx, ty + 47, label, WHITE, bg, 1);

                            // Centered live summary badge (7 chars max = 42px)
                            let summary: [u8; 7] = match cat {
                                0 => {
                                    let mut b = *b"OUT 000";
                                    format_u16_pad(g.output_vol.min(100) as u16, &mut b[4..7], 3);
                                    b
                                }
                                1 => {
                                    let mut b = *b"IN +0dB";
                                    let v = g.input_level_db.clamp(-24, 24);
                                    if v < 0 {
                                        b[2] = b'-';
                                        format_u16_pad((-v) as u16, &mut b[3..5], 2);
                                        if (-v) < 10 { b[2] = b' '; b[3] = b'-'; }
                                    } else {
                                        b[2] = b'+';
                                        format_u16_pad(v as u16, &mut b[3..5], 2);
                                        if v < 10 { b[2] = b' '; b[3] = b'+'; }
                                    }
                                    b
                                }
                                2 => {
                                    if g.midi_channel == 0 {
                                        *b"CH OMNI"
                                    } else {
                                        let mut b = *b"CH   01";
                                        format_u16_pad(g.midi_channel as u16, &mut b[5..7], 2);
                                        b
                                    }
                                }
                                3 => match g.cpu_mode {
                                    0 => *b" AUTO  ",
                                    1 => *b"ECO 528",
                                    2 => *b"STK 600",
                                    3 => *b"BST 720",
                                    4 => *b"TRB 792",
                                    _ => *b"EXT 864",
                                },
                                4 => *b"180s ST",
                                _ => {
                                    let mut b = *b"BRT 075";
                                    format_u16_pad(g.lcd_brightness.clamp(10, 100) as u16, &mut b[4..7], 3);
                                    b
                                }
                            };
                            let sx = tx + (tw.saturating_sub(7 * 6)) / 2;
                            lcd_draw_bytes(sink, sx, ty + 62, &summary, if is_cur { accent } else { MUTED }, bg, 1);
                        }

                        if redraw_all {
                            lcd_draw_rect(sink, 8, 218, 304, 18, TOP_BG);
                            lcd_draw_rect(sink, 8, 218, 304, 1, BORDER);
                            let hint = b"PARA:Select  EDIT:Enter  HOME:Back";
                            let hx = 8 + (304 - (hint.len() as u16) * 6) / 2;
                            lcd_draw_bytes(sink, hx, 224, hint, MUTED, TOP_BG, 1);
                        }
                    }
                    Some(cat_raw) => {
                        let cat = cat_raw.min((GLOBAL_CATEGORY_COUNT - 1) as u8);
                        let accent = GLOBAL_TILE_ACCENTS[cat as usize];
                        let items = global_category_items(cat);
                        let cur_pos = (state.global_cursor as usize).min(items.len() - 1);
                        let prev_pos = (prev.global_cursor as usize).min(items.len() - 1);
                        let cur_item_idx = items[cur_pos] as usize;
                        let prev_item_idx = items[prev_pos] as usize;
                        let show_eq_plot = cat == 0 && cur_item_idx == 12;
                        let prev_show_eq_plot = !redraw_all && cat == 0 && prev_item_idx == 12;

                        let mut rows: [(u8, bool); 16] = [(0, false); 16];
                        let (row_len, cur_row) = build_global_subpage_rows(cat, cur_pos, &mut rows);
                        let top_row = compute_global_subpage_top_row(&rows[..row_len], cur_row);
                        let mut prev_rows: [(u8, bool); 16] = [(0, false); 16];
                        let (prev_row_len, prev_cur_row) = build_global_subpage_rows(cat, prev_pos, &mut prev_rows);
                        let prev_top_row = compute_global_subpage_top_row(&prev_rows[..prev_row_len], prev_cur_row);
                        let scroll_changed = redraw_all || top_row != prev_top_row;

                        // Sub-page context bar (x=8, y=32, w=304, h=24)
                        if redraw_all
                            || state.param_editing != prev.param_editing
                            || show_eq_plot != prev_show_eq_plot
                            || cur_pos != prev_pos
                        {
                            lcd_draw_rect(sink, 8, 32, 304, 24, CARD_BG);
                            lcd_draw_rect(sink, 8, 32, 3, 24, accent);
                            let (hint, hcol): (&[u8], u16) = if state.param_editing {
                                (b"EDITING (PARA/KNOB, Push:OK)", AMBER)
                            } else if show_eq_plot {
                                (b"GLOBAL PARAMETRIC EQ (Push>)", CYAN)
                            } else {
                                match cat {
                                    0 => (b"OUTPUTS, USB AUDIO & EQ", accent),
                                    1 => (b"INPUT TRIM & AUTO-CALIB", accent),
                                    2 => (b"MIDI, EXP PEDAL & SWITCH", accent),
                                    3 => (b"DSP CLOCK, KNOBS & SAVE", accent),
                                    4 => (b"STEREO 180s PHRASE LOOPER", accent),
                                    _ => (b"DISPLAY, BT, POWER & FW", accent),
                                }
                            };
                            lcd_draw_bytes(sink, 16, 41, hint, hcol, CARD_BG, 1);
                        }

                        if show_eq_plot {
                            if redraw_all || !prev_show_eq_plot || !global_item_eq(12, g, &prev.global) {
                                draw_mini_global_eq_curve(sink, 214, 34, 94, 20, g, DIM_PILL, BORDER, CYAN, MUTED);
                            }
                        } else if cat == 2 {
                            if redraw_all
                                || prev_show_eq_plot
                                || state.exp_raw != prev.exp_raw
                                || state.exp_pct != prev.exp_pct
                            {
                                lcd_draw_rect(sink, 214, 34, 94, 20, CARD_BG);
                                let mut exp_hdr = *b"EXP:0000 000%";
                                format_u16_pad(state.exp_raw.min(4095), &mut exp_hdr[4..8], 4);
                                format_u16_pad(state.exp_pct.min(100) as u16, &mut exp_hdr[9..12], 3);
                                lcd_draw_bytes(sink, 224, 41, &exp_hdr, accent, CARD_BG, 1);
                            }
                        } else if redraw_all || cur_pos != prev_pos {
                            lcd_draw_rect(sink, 260, 34, 48, 20, CARD_BG);
                            let mut pos_buf = *b"01/09";
                            format_u16_pad((cur_pos + 1) as u16, &mut pos_buf[0..2], 2);
                            format_u16_pad(items.len() as u16, &mut pos_buf[3..5], 2);
                            lcd_draw_bytes(sink, 274, 41, &pos_buf, MUTED, CARD_BG, 1);
                        }

                        // Clear list area when scroll or subpage changes so headers/rows never leave ghosts
                        if scroll_changed {
                            lcd_draw_rect(sink, 8, 60, 304, 154, BG);
                        }

                        let mut y = 60u16;
                        let mut vis_item_n = 0usize;
                        for &(val, is_hdr) in &rows[top_row..row_len] {
                            let pitch = global_row_pitch(is_hdr);
                            if y + pitch > 214 {
                                break;
                            }
                            if is_hdr {
                                if scroll_changed {
                                    let hdr = GLOBAL_SUB_HEADERS[(val as usize).min(GLOBAL_SUB_HEADERS.len() - 1)];
                                    lcd_draw_rect(sink, 10, y + 6, 300, 1, BORDER);
                                    let hw = (hdr.len() as u16) * 6 + 8;
                                    lcd_draw_rect(sink, 10, y + 2, hw, 9, BG);
                                    lcd_draw_bytes(sink, 14, y + 3, hdr, accent, BG, 1);
                                }
                                y += pitch;
                                continue;
                            }

                            let pos = val as usize;
                            let idx = items[pos] as usize;
                            let is_cur = pos == cur_pos;
                            let was_cur = !redraw_all && pos == prev_pos;
                            let row_bg = if is_cur && state.param_editing {
                                EDIT_BG
                            } else if is_cur {
                                ROW_SEL_BG
                            } else {
                                CARD_BG
                            };
                            let row_bg_changed = scroll_changed
                                || (is_cur != was_cur)
                                || ((is_cur || was_cur) && state.param_editing != prev.param_editing);

                            let (name, val_txt): (&[u8], [u8; 8]) = match idx {
                                0 => (b"Input dB  ", fmt_i32_8(g.input_level_db as i32)),
                                1 => (b"Output Vol", fmt_i32_8(g.output_vol as i32)),
                                2 => (b"No-Cab L  ", fmt_bool_8(g.no_cab_left)),
                                3 => (b"No-Cab R  ", fmt_bool_8(g.no_cab_right)),
                                4 => (b"USB Mode  ", match g.usb_mode {
                                    0 => *b"Normal  ",
                                    1 => *b"DryOut  ",
                                    USB_MODE_FX_LOOP => *b"FX Loop ",
                                    _ => *b"Reamp   ",
                                }),
                                5 => (b"USB Play  ", fmt_i32_8(g.usb_audio_vol as i32)),
                                6 => (b"USB Rec   ", fmt_i32_8(g.usb_rec_vol as i32)),
                                7 => (b"Bluetooth ", fmt_bool_8(state.bt_active)),
                                8 => (b"BT Vol    ", fmt_i32_8(g.bt_vol as i32)),
                                9 => (b"MIDI Ch   ", if g.midi_channel == 0 { *b"Omni    " } else { fmt_i32_8(g.midi_channel as i32) }),
                                10 => (b"MIDI Src  ", match g.midi_in_source {
                                    0 => *b"TRS IN  ",
                                    1 => *b"USB     ",
                                    2 => *b"BT MIDI ",
                                    _ => *b"All     ",
                                }),
                                11 => (b"CC Profile", if g.midi_cc_profile == 0 { *b"Factory " } else { *b"Custom  " }),
                                12 => (
                                    b"Global EQ ",
                                    if !g.eq_enabled {
                                        *b"OFF    >"
                                    } else if g.eq_post {
                                        *b"ON PST >"
                                    } else {
                                        *b"ON PRE >"
                                    },
                                ),
                                13 => (b"EXP Pedal ", *b"OPEN >  "),
                                14 => (b"HP Out    ", if g.hp_mode == 0 { *b"TRS     " } else { *b"TRRS    " }),
                                15 => (b"USB Chrg  ", match g.usb_charge { 0 => *b"Charge  ", 1 => *b"NoPower ", _ => *b"Reverse " }),
                                16 => (b"CPU Mode  ", match g.cpu_mode {
                                    0 => *b"AUTO    ",
                                    1 => *b"ECO 528 ",
                                    2 => *b"STK 600 ",
                                    3 => *b"BST 720 ",
                                    4 => *b"TRB 792 ",
                                    _ => *b"EXT 864 ",
                                }),
                                17 => (b"Screen Brt", fmt_pct_8(g.lcd_brightness)),
                                18 => (b"FS Mode   ", match g.footswitch_mode {
                                    0 => *b"Patch   ",
                                    1 => *b"Stomp   ",
                                    2 => *b"Scenes  ",
                                    3 => *b"Hybrid  ",
                                    _ => *b"Setlist ",
                                }),
                                19 => (b"MIDI TX   ", fmt_bool_8(g.midi_tx_feedback)),
                                20 => (b"MIDI Clk  ", fmt_bool_8(g.midi_clock_sync)),
                                21 => (b"Auto Save ", fmt_bool_8(g.auto_save_preset)),
                                22 => (
                                    b"Knob Step ",
                                    if g.fine_param_step { *b"Fine 0.1" } else { *b"Norm 1.0" },
                                ),
                                23 => (
                                    b"Main Out  ",
                                    match g.main_out_mode {
                                        1 => *b"Mono Sum",
                                        2 => *b"LeftOnly",
                                        _ => *b"Stereo  ",
                                    },
                                ),
                                24 => (b"Looper    ", *b"OPEN >  "),
                                25 => (b"Help Guide", *b"OPEN >  "),
                                26 => (b"DFU Mode  ", *b"REBOOT >"),
                                27 => (b"Gain Calib", *b"RUN 5s >"),
                                28 => (
                                    b"FactoryRst",
                                    if state.factory_reset_arm {
                                        *b"CONFIRM!"
                                    } else {
                                        *b"FULL RST"
                                    },
                                ),
                                29 => (b"TRRS Mic  ", fmt_bool_8(g.trrs_mic_enabled)),
                                30 => (b"Mic Vol   ", fmt_pct_0_8(g.trrs_mic_vol)),
                                _ => (
                                    b"Mic Out   ",
                                    match g.trrs_mic_route {
                                        crate::TRRS_MIC_ROUTE_MONITOR_LIVE => *b"LiveMon ",
                                        crate::TRRS_MIC_ROUTE_USB_34 => *b"USB 3-4 ",
                                        _ => *b"PhoneCam",
                                    },
                                ),
                            };

                            if row_bg_changed {
                                lcd_draw_rect(sink, 8, y, 304, 26, row_bg);
                                if is_cur {
                                    draw_box_outline(
                                        sink,
                                        8,
                                        y,
                                        304,
                                        26,
                                        1,
                                        if state.param_editing { AMBER } else { accent },
                                    );
                                }
                                if vis_item_n < 3 {
                                    let ktag = [b'K', b'1' + (vis_item_n as u8)];
                                    lcd_draw_bytes(sink, 14, y + 9, &ktag, AMBER, row_bg, 1);
                                }
                                lcd_draw_bytes(sink, 34, y + 6, name, WHITE, row_bg, 2);
                            }

                            let val_changed = if idx == 7 {
                                state.bt_active != prev.bt_active
                            } else if idx == 28 {
                                state.factory_reset_arm != prev.factory_reset_arm
                            } else {
                                !global_item_eq(idx, g, &prev.global)
                            };
                            if row_bg_changed || val_changed {
                                let pill_bg = if is_cur && state.param_editing {
                                    EDIT_BG
                                } else {
                                    DIM_PILL
                                };
                                let pill_border = if is_cur && state.param_editing {
                                    AMBER
                                } else if is_cur {
                                    accent
                                } else {
                                    BORDER
                                };
                                lcd_draw_rect(sink, 200, y + 3, 104, 20, pill_bg);
                                draw_box_outline(sink, 200, y + 3, 104, 20, 1, pill_border);
                                let val_col = if idx == 28 && state.factory_reset_arm {
                                    RED
                                } else if is_cur && state.param_editing {
                                    AMBER
                                } else if matches!(idx, 12 | 13 | 24 | 25 | 26 | 27) {
                                    AMBER
                                } else if is_cur {
                                    accent
                                } else {
                                    GREEN
                                };
                                lcd_draw_bytes(sink, 204, y + 6, &val_txt, val_col, pill_bg, 2);
                            }
                            vis_item_n += 1;
                            y += pitch;
                        }

                        if redraw_all {
                            lcd_draw_rect(sink, 8, 218, 304, 18, TOP_BG);
                            lcd_draw_rect(sink, 8, 218, 304, 1, BORDER);
                            let hint = b"PARA:Sel  Push:Edit  BACK:Grid";
                            let hx = 8 + (304 - (hint.len() as u16) * 6) / 2;
                            lcd_draw_bytes(sink, hx, 224, hint, MUTED, TOP_BG, 1);
                        }
                    }
                }
            }
            UiPage::GlobalEqMenu => {
                let g = state.global;
                let cursor = (state.global_eq_cursor as usize).min(GLOBAL_EQ_MENU_ITEMS - 1);
                let prev_cursor = (prev.global_eq_cursor as usize).min(GLOBAL_EQ_MENU_ITEMS - 1);
                if redraw_all || !global_item_eq(11, g, &prev.global) {
                    draw_mini_global_eq_curve(sink, 8, 32, 304, 58, g, DIM_PILL, BORDER, CYAN, MUTED);
                }
                let visible = 4usize;
                let scroll = cursor.saturating_sub(visible - 1);
                let prev_scroll = prev_cursor.saturating_sub(visible - 1);
                for row in 0..visible {
                    let y = 96 + (row as u16) * 34;
                    let idx = scroll + row;
                    let is_cur = idx == cursor;
                    let was_cur = !redraw_all && idx == prev_cursor;
                    let row_bg = if is_cur && state.param_editing {
                        EDIT_BG
                    } else if is_cur {
                        ROW_SEL_BG
                    } else {
                        CARD_BG
                    };
                    let row_bg_changed = redraw_all
                        || scroll != prev_scroll
                        || (is_cur != was_cur)
                        || ((is_cur || was_cur) && state.param_editing != prev.param_editing);
                    let (name, val_txt): (&[u8], [u8; 8]) = match idx {
                        0 => (b"EQ Enable ", fmt_bool_8(g.eq_enabled)),
                        1 => (b"EQ Pos    ", if g.eq_post { *b"POST    " } else { *b"PRE     " }),
                        2 => (b"Low Cut   ", fmt_freq_8(g.eq_low_cut_hz)),
                        3 => (b"High Cut  ", fmt_freq_8(g.eq_high_cut_hz)),
                        4 => (b"B1 Type   ", if (g.eq_band_types & 1) == 0 { *b"LowShlf " } else { *b"Peak    " }),
                        5 => (b"B1 Freq   ", fmt_freq_8(g.eq_bands[0].freq_hz)),
                        6 => (b"B1 Gain   ", fmt_tenth_8(g.eq_bands[0].gain_db10 as i32, true, b"dB")),
                        7 => (b"B1 Q      ", fmt_tenth_8(g.eq_bands[0].q_x10 as i32, false, b"")),
                        8 => (b"B2 Freq   ", fmt_freq_8(g.eq_bands[1].freq_hz)),
                        9 => (b"B2 Gain   ", fmt_tenth_8(g.eq_bands[1].gain_db10 as i32, true, b"dB")),
                        10 => (b"B2 Q      ", fmt_tenth_8(g.eq_bands[1].q_x10 as i32, false, b"")),
                        11 => (b"B3 Freq   ", fmt_freq_8(g.eq_bands[2].freq_hz)),
                        12 => (b"B3 Gain   ", fmt_tenth_8(g.eq_bands[2].gain_db10 as i32, true, b"dB")),
                        13 => (b"B3 Q      ", fmt_tenth_8(g.eq_bands[2].q_x10 as i32, false, b"")),
                        14 => (b"B4 Type   ", if (g.eq_band_types & 2) == 0 { *b"HiShlf  " } else { *b"Peak    " }),
                        15 => (b"B4 Freq   ", fmt_freq_8(g.eq_bands[3].freq_hz)),
                        16 => (b"B4 Gain   ", fmt_tenth_8(g.eq_bands[3].gain_db10 as i32, true, b"dB")),
                        _ => (b"B4 Q      ", fmt_tenth_8(g.eq_bands[3].q_x10 as i32, false, b"")),
                    };
                    if row_bg_changed {
                        lcd_draw_rect(sink, 8, y, 304, 30, row_bg);
                        if is_cur {
                            draw_box_outline(sink, 
                                8,
                                y,
                                304,
                                30,
                                1,
                                if state.param_editing { AMBER } else { CYAN },
                            );
                        }
                        if row < 3 {
                            let ktag = [b'K', b'1' + (row as u8)];
                            lcd_draw_bytes(sink, 14, y + 11, &ktag, AMBER, row_bg, 1);
                        }
                        lcd_draw_bytes(sink, 38, y + 8, name, WHITE, row_bg, 2);
                    }
                    if row_bg_changed || !global_eq_item_eq(idx, g, &prev.global) {
                        let val_col = if is_cur { CYAN } else { GREEN };
                        lcd_draw_bytes(sink, 204, y + 8, &val_txt, val_col, row_bg, 2);
                    }
                }
            }
            UiPage::ExpMenu => {
                if redraw_all || cal_mode_changed {
                    lcd_draw_rect(sink, 8, 34, 304, 26, CARD_BG);
                }
                let in_cal = state.exp_cal_step != 0;
                let was_in_cal = !redraw_all && prev.exp_cal_step != 0;
                let g = state.global;
                if redraw_all
                    || cal_mode_changed
                    || state.param_editing != prev.param_editing
                    || state.exp_draft_dirty != prev.exp_draft_dirty
                    || in_cal != was_in_cal
                {
                    let (hint, col): (&[u8; 32], u16) = if in_cal {
                        (b"EXP CALIBRATION  BACK:Cancel    ", AMBER)
                    } else if state.param_editing {
                        (b"EDITING (Push:Apply BACK:Undo)  ", AMBER)
                    } else if state.exp_draft_dirty {
                        (b"PENDING (Push:Apply BACK:Apply) ", AMBER)
                    } else {
                        (b"EXP PEDAL (PARA:Sel Push:Edit)  ", MUTED)
                    };
                    lcd_draw_bytes(sink, 14, 43, hint, col, CARD_BG, 1);
                }

                let cal_tgt = state.exp_cal_target.min(1);
                let cal_raw = if cal_tgt == 0 { state.exp_raw } else { state.exp2_raw };
                let cal_pct = if cal_tgt == 0 { state.exp_pct } else { state.exp2_pct };
                if in_cal {
                    if redraw_all
                        || cal_mode_changed
                        || cal_raw != (if prev.exp_cal_target == 0 { prev.exp_raw } else { prev.exp2_raw })
                        || cal_pct != (if prev.exp_cal_target == 0 { prev.exp_pct } else { prev.exp2_pct })
                        || state.exp_cal_target != prev.exp_cal_target
                    {
                        let mut exp_hdr = *b"EXP:0000 000%";
                        format_u16_pad(cal_raw.min(4095), &mut exp_hdr[4..8], 4);
                        format_u16_pad(cal_pct.min(100) as u16, &mut exp_hdr[9..12], 3);
                        lcd_draw_bytes(sink, 222, 43, &exp_hdr, CYAN, CARD_BG, 1);
                    }
                } else if redraw_all
                    || cal_mode_changed
                    || state.exp_pct != prev.exp_pct
                    || state.exp2_pct != prev.exp2_pct
                    || g.exp_source != prev.global.exp_source
                    || g.ext_jack_mode != prev.global.ext_jack_mode
                    || g.exp_curve != prev.global.exp_curve
                    || g.exp_invert != prev.global.exp_invert
                    || g.exp_auto_engage != prev.global.exp_auto_engage
                    || g.exp2_auto_engage != prev.global.exp2_auto_engage
                {
                    let show_exp2 = g.exp_source == 1 && g.ext_jack_mode == 1;
                    let mut exp_hdr = if show_exp2 { *b"E2:000%" } else { *b"E1:000%" };
                    let live_pct = if show_exp2 { state.exp2_pct } else { state.exp_pct };
                    let auto_thr = if show_exp2 { g.exp2_auto_engage } else { g.exp_auto_engage };
                    format_u16_pad(live_pct.min(100) as u16, &mut exp_hdr[3..6], 3);
                    lcd_draw_bytes(sink, 204, 43, &exp_hdr, CYAN, CARD_BG, 1);
                    draw_mini_exp_curve(sink, 250, 36, 58, 22, g, live_pct, auto_thr, DIM_PILL, BORDER, CYAN, AMBER, GREEN);
                }

                if in_cal {
                    if redraw_all {
                        lcd_draw_rect(sink, 8, 66, 304, 162, CARD_BG);
                        draw_box_outline(sink, 8, 66, 304, 162, 1, AMBER);
                        lcd_draw_bytes(sink, 212, 138, b"RANGE: 0..4095", MUTED, CARD_BG, 1);
                        lcd_draw_bytes(sink, 18, 206, b"PARA/EDIT/SAVE: Capture  BACK:Exit", GREEN, CARD_BG, 1);
                    }
                    if redraw_all
                        || state.exp_cal_step != prev.exp_cal_step
                        || state.exp_cal_target != prev.exp_cal_target
                    {
                        let (title, instr): (&[u8; 20], &[u8; 36]) = match (cal_tgt, state.exp_cal_step) {
                            (0, 1) => (
                                b"STEP 1/2: EXP1 HEEL ",
                                b"Move BUILT-IN EXP ALL THE WAY DOWN  ",
                            ),
                            (0, _) => (
                                b"STEP 2/2: EXP1 TOE  ",
                                b"Move BUILT-IN EXP ALL THE WAY FWD   ",
                            ),
                            (_, 1) => (
                                b"STEP 1/2: EXP2 HEEL ",
                                b"Move EXT EXP2 ALL THE WAY DOWN      ",
                            ),
                            (_, _) => (
                                b"STEP 2/2: EXP2 TOE  ",
                                b"Move EXT EXP2 ALL THE WAY FORWARD   ",
                            ),
                        };
                        lcd_draw_bytes(sink, 18, 78, title, AMBER, CARD_BG, 2);
                        lcd_draw_bytes(sink, 18, 108, instr, WHITE, CARD_BG, 1);
                    }
                    let prev_cal_raw = if prev.exp_cal_target == 0 { prev.exp_raw } else { prev.exp2_raw };
                    if redraw_all || cal_raw != prev_cal_raw || state.exp_cal_target != prev.exp_cal_target {
                        let mut raw_buf = *b"RAW ADC: 0000";
                        format_u16_pad(cal_raw.min(4095), &mut raw_buf[9..13], 4);
                        lcd_draw_bytes(sink, 18, 132, &raw_buf, CYAN, CARD_BG, 2);

                        let fill_w = ((cal_raw.min(4095) as u32 * 284) / 4095) as u16;
                        draw_h_bar(sink, 18, 160, 284, 14, fill_w, BLUE, DIM_PILL);
                    }
                    let cal_min = if cal_tgt == 0 { g.exp_cal_min } else { g.exp2_cal_min };
                    let cal_max = if cal_tgt == 0 { g.exp_cal_max } else { g.exp2_cal_max };
                    let prev_min = if prev.exp_cal_target == 0 {
                        prev.global.exp_cal_min
                    } else {
                        prev.global.exp2_cal_min
                    };
                    let prev_max = if prev.exp_cal_target == 0 {
                        prev.global.exp_cal_max
                    } else {
                        prev.global.exp2_cal_max
                    };
                    if redraw_all
                        || cal_min != prev_min
                        || cal_max != prev_max
                        || state.exp_cal_step != prev.exp_cal_step
                        || state.exp_cal_target != prev.exp_cal_target
                    {
                        let mut cal_line = *b"CAL MIN: 0000    MAX: 0000  ";
                        format_u16_pad(cal_min.min(4095), &mut cal_line[9..13], 4);
                        format_u16_pad(cal_max.min(4095), &mut cal_line[22..26], 4);
                        lcd_draw_bytes(sink, 18, 184, &cal_line, WHITE, CARD_BG, 1);
                    }
                } else {
                    let cursor = (state.exp_cursor as usize).min(EXP_MENU_ITEMS - 1);
                    let visible = 5usize;
                    let scroll = cursor.saturating_sub(visible - 1);

                    let prev_cursor = (prev.exp_cursor as usize).min(EXP_MENU_ITEMS - 1);
                    let prev_scroll = prev_cursor.saturating_sub(visible - 1);

                    let fmt_target = |tgt: u8| -> [u8; 8] {
                        match tgt {
                            0 => *b"Preset  ",
                            1 => *b"Wah Pos ",
                            2 => *b"Vol Blk ",
                            3 => *b"Out Vol ",
                            4 => *b"AmpGain ",
                            5 => *b"Dly Mix ",
                            7 => *b"PitchBnd",
                            _ => *b"Off     ",
                        }
                    };

                    for row in 0..visible {
                        let y = 66 + (row as u16) * 33;
                        let idx = scroll + row;
                        let is_cur = idx == cursor;
                        let was_cur = !redraw_all && idx == prev_cursor;
                        let row_bg = if is_cur && state.param_editing {
                            EDIT_BG
                        } else if is_cur {
                            ROW_SEL_BG
                        } else {
                            CARD_BG
                        };

                        let row_bg_changed = redraw_all
                            || scroll != prev_scroll
                            || (is_cur != was_cur)
                            || ((is_cur || was_cur) && state.param_editing != prev.param_editing);

                        let (name, val_txt): (&[u8], [u8; 8]) = match idx {
                            0 => (
                                b"EXP Source",
                                match g.exp_source {
                                    0 => *b"BuiltIn ",
                                    1 => *b"Ext EXP ",
                                    _ => *b"Both    ",
                                },
                            ),
                            1 => (
                                b"EXP/FS IN ",
                                match g.ext_jack_mode {
                                    0 => *b"Dual FS ",
                                    1 => *b"Ext EXP ",
                                    _ => *b"TRS MIDI",
                                },
                            ),
                            2 => (b"EXP1 Tgt  ", fmt_target(g.exp_target)),
                            3 => (b"EXP1 Min  ", fmt_i32_8(g.exp_cal_min as i32)),
                            4 => (b"EXP1 Max  ", fmt_i32_8(g.exp_cal_max as i32)),
                            5 => (b"EXP1 Cal  ", *b"CALIB > "),
                            6 => (b"EXP2 Tgt  ", fmt_target(g.exp2_target)),
                            7 => (b"EXP2 Min  ", fmt_i32_8(g.exp2_cal_min as i32)),
                            8 => (b"EXP2 Max  ", fmt_i32_8(g.exp2_cal_max as i32)),
                            9 => (b"EXP2 Cal  ", *b"CALIB > "),
                            10 => (
                                b"EXP Curve ",
                                match g.exp_curve {
                                    1 => *b"Log     ",
                                    2 => *b"Exp     ",
                                    3 => *b"S-Curve ",
                                    _ => *b"Linear  ",
                                },
                            ),
                            11 => (b"EXP Inv   ", fmt_bool_8(g.exp_invert)),
                            12 => (b"E1 AutoEng", fmt_auto_eng_8(g.exp_auto_engage)),
                            13 => (b"E2 AutoEng", fmt_auto_eng_8(g.exp2_auto_engage)),
                            _ => (b"E1 Toe Thr", fmt_auto_eng_8(g.exp1_toe_thresh)),
                        };

                        if row_bg_changed {
                            lcd_draw_rect(sink, 8, y, 304, 30, row_bg);
                            if is_cur {
                                draw_box_outline(sink, 
                                    8,
                                    y,
                                    304,
                                    30,
                                    1,
                                    if state.param_editing { AMBER } else { CYAN },
                                );
                            }
                            if row < 3 {
                                let ktag = [b'K', b'1' + (row as u8)];
                                lcd_draw_bytes(sink, 14, y + 11, &ktag, AMBER, row_bg, 1);
                            }
                            lcd_draw_bytes(sink, 38, y + 8, name, WHITE, row_bg, 2);
                        }

                        if row_bg_changed
                            || (is_cur && state.exp_draft_dirty != prev.exp_draft_dirty)
                            || !exp_item_eq(idx, g, &prev.global)
                        {
                            let val_col = if idx == 5 || idx == 9 || (is_cur && (state.param_editing || state.exp_draft_dirty)) {
                                AMBER
                            } else if is_cur {
                                CYAN
                            } else {
                                GREEN
                            };
                            lcd_draw_bytes(sink, 204, y + 8, &val_txt, val_col, row_bg, 2);
                        }
                    }
                }
            }
            UiPage::StompGig => {
                // Full-Screen High-Contrast Stomp Deck (18px slim top bar + 2x4 large pedal tiles + slim footer).
                if redraw_all
                    || state.slot != prev.slot
                    || preset_name != prev.preset_name
                    || state.active_scene != prev.active_scene
                    || state.clock_bpm != prev.clock_bpm
                    || state.battery_pct != prev.battery_pct
                    || state.tap_tempo_active != prev.tap_tempo_active
                    || state.tap_blink_on != prev.tap_blink_on
                {
                    lcd_draw_rect(sink, 0, 0, LCD_WIDTH, 18, TOP_BG);
                    lcd_draw_rect(sink, 0, 18, LCD_WIDTH, 1, BORDER);
                    let mut pbuf = [b'P', b'0', b'0', b'1'];
                    format_u16_pad(
                        crate::normalize_preset_slot(state.slot),
                        &mut pbuf[1..4],
                        3,
                    );
                    lcd_draw_bytes(sink, 6, 5, &pbuf, AMBER, TOP_BG, 1);
                    lcd_draw_bytes(sink, 36, 5, &preset_name[..10], WHITE, TOP_BG, 1);
                    let sc = state.active_scene.min(3);
                    lcd_draw_rect(sink, 108, 3, 24, 12, AMBER);
                    let sc_lbl = [b'S', b'1' + sc];
                    lcd_draw_bytes(sink, 114, 5, &sc_lbl, BG, AMBER, 1);
                    if state.tap_tempo_active {
                        let t_bg = if state.tap_blink_on { AMBER } else { rgb565(64, 48, 12) };
                        lcd_draw_rect(sink, 140, 3, 38, 12, t_bg);
                        lcd_draw_bytes(sink, 147, 5, b"TAP!", BG, t_bg, 1);
                    }
                    let mut bpm_buf = *b"BPM:---";
                    if state.clock_bpm >= 40 {
                        format_u16_pad(state.clock_bpm.min(999), &mut bpm_buf[4..7], 3);
                    }
                    lcd_draw_bytes(
                        sink,
                        196,
                        5,
                        &bpm_buf,
                        if state.clock_bpm >= 40 { CYAN } else { MUTED },
                        TOP_BG,
                        1,
                    );
                    let mut bat_buf = *b"100%";
                    format_u16_pad((state.battery_pct.min(100)) as u16, &mut bat_buf[0..3], 3);
                    lcd_draw_bytes(
                        sink,
                        288,
                        5,
                        &bat_buf,
                        if state.battery_pct <= 20 { RED } else { GREEN },
                        TOP_BG,
                        1,
                    );
                }

                let hash_changed = cur_snap.stomp_cfg_hash != prev.stomp_cfg_hash;
                let toast_changed = cur_snap.mode_toast_hash != prev.mode_toast_hash;
                let help_closed = !state.stomp_help_open && prev.stomp_help_open;
                for idx in 0..8usize {
                    let bit = 1u16 << idx;
                    let on = (state.stomp_active_mask & bit) != 0;
                    let was_on = (prev.stomp_active_mask & bit) != 0;
                    if !redraw_all && !hash_changed && !toast_changed && !help_closed && on == was_on {
                        continue;
                    }
                    let stomp = &state.midi_cfg.stomps[idx];
                    let col = (idx % 4) as u16;
                    let row = (idx / 4) as u16;
                    let tx = 4 + col * 79;
                    let ty = 22 + row * 100;
                    let tw = 75u16;
                    let th = 96u16;
                    let t0 = stomp.targets[0];
                    let base_col = match stomp.led_color {
                        1 => RED,
                        2 => GREEN,
                        3 => AMBER,
                        4 => BLUE,
                        5 => AMP_MIX_COL,
                        6 => CYAN,
                        _ => match t0.kind {
                            1 | 2 | 3 => BLOCK_COLORS[(state.block_categories[t0.slot.min(11) as usize] as usize).min(CATEGORY_COUNT - 1)],
                            4 | 9 => GREEN,
                            5 => AMBER,
                            _ => CYAN,
                        },
                    };
                    let en = stomp.enabled;
                    let active_visual = en && on;
                    let tile_bg = if active_visual {
                        rgb565(24, 30, 38)
                    } else {
                        rgb565(14, 16, 21)
                    };
                    let frame_col = if active_visual { base_col } else { BORDER };
                    let led_col = if !en {
                        EMPTY_COL
                    } else if active_visual {
                        base_col
                    } else {
                        dim_rgb565(base_col)
                    };

                    lcd_draw_rect(sink, tx, ty, tw, th, tile_bg);
                    draw_box_outline(sink, tx, ty, tw, th, if active_visual { 2 } else { 1 }, frame_col);

                    // Top-left FS assignment badge
                    let (badge_txt, badge_bg, badge_fg): (&[u8], u16, u16) = match idx {
                        0 => (b"FS A", if en { AMBER } else { DIM_PILL }, if en { BG } else { EMPTY_COL }),
                        1 => (b"FS B", if en { AMBER } else { DIM_PILL }, if en { BG } else { EMPTY_COL }),
                        2 => (b" M3 ", DIM_PILL, if en { CYAN } else { EMPTY_COL }),
                        3 => (b" M4 ", DIM_PILL, if en { CYAN } else { EMPTY_COL }),
                        4 => (b" M5 ", DIM_PILL, if en { CYAN } else { EMPTY_COL }),
                        5 => (b" M6 ", DIM_PILL, if en { CYAN } else { EMPTY_COL }),
                        6 => (b" M7 ", DIM_PILL, if en { CYAN } else { EMPTY_COL }),
                        _ => (b" M8 ", DIM_PILL, if en { CYAN } else { EMPTY_COL }),
                    };
                    lcd_draw_rect(sink, tx + 5, ty + 5, 30, 12, badge_bg);
                    lcd_draw_bytes(sink, tx + 8, ty + 7, badge_txt, badge_fg, badge_bg, 1);

                    // Top-right glowing LED dot (10x10)
                    lcd_draw_rect(sink, tx + tw - 16, ty + 6, 10, 10, led_col);
                    if active_visual {
                        lcd_draw_rect(sink, tx + tw - 13, ty + 9, 4, 4, WHITE);
                    }

                    // Large 2x high-contrast center pedal label
                    let mut short3 = *b"---";
                    let mut sub_lbl = [b' '; 10];
                    let dup_label = |slot_i: usize, out_lbl: &mut [u8; 3], out_sub: &mut [u8; 10]| {
                        let cat = state.block_categories[slot_i.min(11)];
                        let bname = BLOCK_NAMES[(cat as usize).min(CATEGORY_COUNT - 1)];
                        out_lbl.copy_from_slice(bname);
                        let mut total = 0usize;
                        let mut ord = 1usize;
                        for k in 0..12usize {
                            if (state.empty_mask & (1u16 << k)) == 0 && state.block_categories[k] == cat {
                                total += 1;
                                if k < slot_i {
                                    ord += 1;
                                }
                            }
                        }
                        if total > 1 {
                            copy_label(out_sub, b"BLK #0    ");
                            out_sub[5] = b'0' + (ord.min(9) as u8);
                        } else {
                            copy_label(out_sub, if active_visual { b"ACTIVE" } else { b"BYPASS" });
                        }
                    };
                    if !en {
                        copy_label(&mut sub_lbl, b"Disabled");
                    } else {
                        match t0.kind {
                            1 => {
                                let extra = stomp.targets[1..].iter().filter(|t| t.kind != 0).count();
                                dup_label(t0.slot.min(11) as usize, &mut short3, &mut sub_lbl);
                                if extra > 0 {
                                    copy_label(&mut sub_lbl, b"+X FX BLK");
                                    sub_lbl[1] = b'0' + (extra as u8);
                                }
                            }
                            2 => { short3 = *b"A/B"; copy_label(&mut sub_lbl, b"AMP SWAP"); }
                            3 => { short3 = *b"MOD"; copy_label(&mut sub_lbl, b"BLK MODE"); }
                            4 => { short3 = *b"TAP"; copy_label(&mut sub_lbl, b"TEMPO"); }
                            5 => { short3 = *b"TUN"; copy_label(&mut sub_lbl, b"TUNER"); }
                            6 => { short3 = *b"FS "; copy_label(&mut sub_lbl, b"MODE"); }
                            7 => { short3 = *b"P+ "; copy_label(&mut sub_lbl, b"PRESET +"); }
                            8 => { short3 = *b"P- "; copy_label(&mut sub_lbl, b"PRESET -"); }
                            9 => { short3 = *b"DRM"; copy_label(&mut sub_lbl, b"DRUMS"); }
                            10 => {
                                short3 = *b"S1 ";
                                short3[1] = b'1' + t0.param.min(3);
                                copy_label(&mut sub_lbl, b"SCENE");
                            }
                            11 => { short3 = *b"S+ "; copy_label(&mut sub_lbl, b"SCENE +"); }
                            12 => { short3 = *b"S- "; copy_label(&mut sub_lbl, b"SCENE -"); }
                            13 => { short3 = *b"REC"; copy_label(&mut sub_lbl, b"LOOPER"); }
                            14 => { short3 = *b"STP"; copy_label(&mut sub_lbl, b"LOOPER"); }
                            15 => {
                                let mask = if stomp.block_mask != 0 {
                                    stomp.block_mask
                                } else {
                                    1u16 << (t0.slot.min(11) as usize)
                                };
                                let cnt = mask.count_ones() as u8;
                                if cnt <= 1 {
                                    let si = (0..12).find(|&k| ((mask >> k) & 1) != 0).unwrap_or(t0.slot.min(11) as usize);
                                    dup_label(si, &mut short3, &mut sub_lbl);
                                } else {
                                    short3 = [b'0' + cnt.min(9), b'x', b'F'];
                                    copy_label(&mut sub_lbl, b"MULTI FX");
                                }
                            }
                            16 => { short3 = *b"A/B"; copy_label(&mut sub_lbl, b"SLOT SWAP"); }
                            17 => { short3 = *b"CLR"; copy_label(&mut sub_lbl, b"LOOPER"); }
                            _ => { short3 = *b"---"; copy_label(&mut sub_lbl, b"Unmapped"); }
                        }
                    }
                    lcd_draw_bytes(
                        sink,
                        tx + 20,
                        ty + 34,
                        &short3,
                        if active_visual { WHITE } else if en { MUTED } else { EMPTY_COL },
                        tile_bg,
                        2,
                    );
                    lcd_draw_bytes(
                        sink,
                        tx + 8,
                        ty + 58,
                        &sub_lbl,
                        if active_visual { GREEN } else if en { MUTED } else { EMPTY_COL },
                        tile_bg,
                        1,
                    );

                    // Bottom bar: ON/BYP + trigger mode + CC badge
                    let mut foot = [b' '; 10];
                    if stomp.trigger_kind == 0 && idx < 2 {
                        foot[..5].copy_from_slice(b"HW FS");
                    } else {
                        foot[0] = if stomp.trigger_kind == 2 { b'N' } else { b'C' };
                        format_u16_pad(stomp.trigger_num as u16, &mut foot[1..4], 3);
                    }
                    foot[8] = match stomp.behavior {
                        1 => b'M',
                        2 => b'T',
                        _ => b'L',
                    };
                    lcd_draw_bytes(sink, tx + 8, ty + 76, &foot, if en { AMBER } else { EMPTY_COL }, tile_bg, 1);
                }

                if redraw_all || toast_changed || state.midi_learn_active != prev.midi_learn_active {
                    lcd_draw_rect(sink, 0, 222, LCD_WIDTH, 18, TOP_BG);
                    if state.midi_learn_active {
                        lcd_draw_bytes(sink, 54, 227, b"MIDI LEARN: PRESS ANY SWITCH", AMBER, TOP_BG, 1);
                    } else {
                        lcd_draw_bytes(sink, 10, 227, b"HOLD A:TAP   HOLD B:MODE   A+B:TUNER   EDIT:HELP", MUTED, TOP_BG, 1);
                    }
                }
                if let Some(toast) = state.mode_toast {
                    lcd_draw_rect(sink, 72, 102, 176, 36, rgb565(18, 22, 28));
                    draw_box_outline(sink, 72, 102, 176, 36, 2, AMBER);
                    let tx = 160u16.saturating_sub((toast.len() as u16 * 12) / 2);
                    lcd_draw_bytes(sink, tx, 113, toast, AMBER, rgb565(18, 22, 28), 2);
                }
                if state.stomp_help_open && (redraw_all || !prev.stomp_help_open) {
                    lcd_draw_rect(sink, 14, 30, 292, 184, CARD_BG);
                    draw_box_outline(sink, 14, 30, 292, 184, 1, CYAN);
                    lcd_draw_bytes(sink, 24, 38, b"STOMP DECK GUIDE", AMBER, CARD_BG, 2);
                    lcd_draw_bytes(sink, 24, 62,  b"Hold FS B  : Cycle Preset/Stomp/Scene", WHITE, CARD_BG, 1);
                    lcd_draw_bytes(sink, 24, 78,  b"Hold FS A  : Tap Tempo (2.5s timeout)", CYAN, CARD_BG, 1);
                    lcd_draw_bytes(sink, 24, 94,  b"A+B Tap    : Tuner [A]Mute/Byp [B]Exit", WHITE, CARD_BG, 1);
                    lcd_draw_bytes(sink, 24, 110, b"A+B Hold   : Cycle All 4 FS Modes", MUTED, CARD_BG, 1);
                    lcd_draw_bytes(sink, 24, 126, b"CAB -> IR  : 512 | 1024 | 2048 Taps", MUTED, CARD_BG, 1);
                    lcd_draw_bytes(sink, 24, 142, b"PRE Model  : Poly Drop (-1..-12 st)", AMBER, CARD_BG, 1);
                    lcd_draw_bytes(sink, 24, 158, b"MIDI Map   : Factory CC Map / Custom", MUTED, CARD_BG, 1);
                    lcd_draw_bytes(sink, 24, 180, b"PARA: Rig Blocks   EDIT/BACK: Close", GREEN, CARD_BG, 1);
                }
            }
            UiPage::Looper => {
                use crate::looper::LooperState;
                let lp = state.looper;
                let plp = prev.looper;
                if redraw_all {
                    lcd_draw_rect(sink, 8, 34, 304, 184, CARD_BG);
                    draw_box_outline(sink, 8, 34, 304, 184, 1, BORDER);
                    lcd_draw_bytes(sink, 16, 44, b"SDRAM HARDWARE LOOPER", CYAN, CARD_BG, 2);
                    lcd_draw_bytes(sink, 16, 178, b"K1:Route  K2:Level  K3:Feedback", AMBER, CARD_BG, 1);
                    lcd_draw_bytes(sink, 16, 194, b"FSA:Rec/Play/Odub  FSB:Stop/Hold:Clr", MUTED, CARD_BG, 1);
                    lcd_draw_bytes(sink, 16, 224, b"PARA:Undo   FSA+B(Hold)/BACK:Home", MUTED, BG, 1);
                }
                if redraw_all || lp.state != plp.state || lp.stereo_hw != plp.stereo_hw {
                    let (tag, bg_c) = match lp.state {
                        LooperState::Recording => (*b" REC  ", RED),
                        LooperState::Playing => (*b" PLAY ", GREEN),
                        LooperState::Overdubbing => (*b" ODUB ", AMBER),
                        LooperState::Stopped => (*b" STOP ", MUTED),
                        LooperState::Empty => (*b"EMPTY ", EMPTY_COL),
                    };
                    lcd_draw_rect(sink, 16, 72, 92, 26, bg_c);
                    lcd_draw_bytes(sink, 22, 78, &tag, BG, bg_c, 2);
                    let ch_lbl = if lp.stereo_hw { b"180s ST" } else { b"180s MN" };
                    lcd_draw_bytes(sink, 246, 78, ch_lbl, MUTED, CARD_BG, 1);
                }
                if redraw_all
                    || lp.pos_ms / 100 != plp.pos_ms / 100
                    || lp.len_ms / 100 != plp.len_ms / 100
                    || lp.state != plp.state
                {
                    let fmt_mmss = |ms: u32, dst: &mut [u8; 5]| {
                        let secs = ms / 1000;
                        let m = (secs / 60).min(99) as u16;
                        let s = (secs % 60) as u16;
                        format_u16_pad(m, &mut dst[0..2], 2);
                        dst[2] = b':';
                        format_u16_pad(s, &mut dst[3..5], 2);
                    };
                    let mut tbuf = *b"00:00 / 00:00";
                    let mut p = [b'0'; 5];
                    let mut l = [b'0'; 5];
                    fmt_mmss(lp.pos_ms, &mut p);
                    fmt_mmss(if lp.len_ms > 0 { lp.len_ms } else { lp.max_ms }, &mut l);
                    tbuf[0..5].copy_from_slice(&p);
                    tbuf[8..13].copy_from_slice(&l);
                    lcd_draw_bytes(sink, 118, 78, &tbuf, WHITE, CARD_BG, 2);

                    let denom = if lp.state == LooperState::Recording {
                        lp.max_ms.max(1)
                    } else {
                        lp.len_ms.max(1)
                    };
                    let bar_w = (((lp.pos_ms.min(denom) as u64) * 280) / (denom as u64)).clamp(0, 280) as u16;
                    let fill_col = match lp.state {
                        LooperState::Recording => RED,
                        LooperState::Overdubbing => AMBER,
                        LooperState::Playing => GREEN,
                        _ => CYAN,
                    };
                    draw_box_outline(sink, 16, 108, 284, 14, 1, BORDER);
                    draw_h_bar(sink, 18, 110, 280, 10, bar_w, fill_col, BG);
                }
                if redraw_all
                    || lp.post_fx != plp.post_fx
                    || lp.level_pct != plp.level_pct
                    || lp.feedback_pct != plp.feedback_pct
                {
                    lcd_draw_rect(sink, 16, 134, 288, 28, CARD_BG);
                    let rt = if lp.post_fx { b"PostFX" } else { b"Pre-FX" };
                    lcd_draw_bytes(sink, 16, 140, rt, CYAN, CARD_BG, 2);
                    let mut lv = *b"LVL:000%";
                    format_u16_pad(lp.level_pct as u16, &mut lv[4..7], 3);
                    lcd_draw_bytes(sink, 106, 140, &lv, WHITE, CARD_BG, 2);
                    let mut fb = *b"FB:000%";
                    format_u16_pad(lp.feedback_pct as u16, &mut fb[3..6], 3);
                    lcd_draw_bytes(sink, 216, 140, &fb, GREEN, CARD_BG, 2);
                }
            }
            UiPage::DrumMenu => {
                if redraw_all || state.param_editing != prev.param_editing {
                    lcd_draw_rect(sink, 8, 32, 304, 20, CARD_BG);
                    let (hint, col): (&[u8], u16) = if state.param_editing {
                        (b"EDITING  PARA:Val  Push:Done", AMBER)
                    } else {
                        (b"HOLD DRUM/BACK:Home  FSA:Play", MUTED)
                    };
                    lcd_draw_bytes(sink, 10, 38, hint, col, CARD_BG, 1);
                }
                if redraw_all {
                    lcd_draw_rect(sink, 8, 214, 304, 22, BG);
                    lcd_draw_bytes(sink, 16, 222, b"K1:Style  K2:BPM  K3:Level  FSB:Tap", AMBER, BG, 1);
                }
                let cursor = (state.drum_cursor as usize).min(DRUM_MENU_ITEMS - 1);
                let prev_cursor = (prev.drum_cursor as usize).min(DRUM_MENU_ITEMS - 1);
                for idx in 0..DRUM_MENU_ITEMS {
                    let y = 56 + (idx as u16) * 26;
                    let is_cur = idx == cursor;
                    let was_cur = !redraw_all && idx == prev_cursor;
                    let row_bg = if is_cur && state.param_editing {
                        EDIT_BG
                    } else if is_cur {
                        ROW_SEL_BG
                    } else {
                        CARD_BG
                    };
                    let row_bg_changed = redraw_all
                        || (is_cur != was_cur)
                        || ((is_cur || was_cur) && state.param_editing != prev.param_editing);
                    let val_changed = match idx {
                        0 => state.drum_enabled != prev.drum_enabled,
                        1 => state.drum_style != prev.drum_style,
                        2 => state.drum_bpm != prev.drum_bpm,
                        3 => state.drum_subdivision != prev.drum_subdivision,
                        4 => state.drum_volume != prev.drum_volume,
                        _ => state.drum_sync != prev.drum_sync,
                    };
                    if !row_bg_changed && !val_changed {
                        continue;
                    }
                    let (name, val_txt, base_col): (&[u8], [u8; 10], u16) = match idx {
                        0 => (
                            b"Play      ",
                            if state.drum_enabled { *b"ON        " } else { *b"OFF       " },
                            if state.drum_enabled { GREEN } else { MUTED },
                        ),
                        1 => (
                            b"Style     ",
                            match state.drum_style % crate::drums::DRUM_STYLE_COUNT {
                                0 => *b"Rock  4/4 ",
                                1 => *b"Funk  4/4 ",
                                2 => *b"DnB   4/4 ",
                                3 => *b"Metal 4/4 ",
                                4 => *b"Pop   4/4 ",
                                5 => *b"Click 4/4 ",
                                6 => *b"Punk  4/4 ",
                                7 => *b"Ballad 4/4",
                                8 => *b"Indie 4/4 ",
                                9 => *b"Swing 4/4 ",
                                10 => *b"Bossa 4/4 ",
                                11 => *b"Waltz 3/4 ",
                                12 => *b"Blues 6/8 ",
                                13 => *b"Rock  6/8 ",
                                14 => *b"Odd   5/4 ",
                                _ => *b"Prog  7/8 ",
                            },
                            CYAN,
                        ),
                        2 => {
                            let mut b = *b"120 BPM   ";
                            format_u16_pad((state.drum_bpm as u16).clamp(40, 250), &mut b[0..3], 3);
                            (b"Global BPM", b, WHITE)
                        }
                        3 => (
                            b"Division  ",
                            match state.drum_subdivision % crate::drums::DRUM_SUBDIV_COUNT {
                                1 => *b"1/8       ",
                                2 => *b"1/2       ",
                                3 => *b"1/8T      ",
                                4 => *b"1/16      ",
                                _ => *b"1/4       ",
                            },
                            CYAN,
                        ),
                        4 => {
                            let mut b = *b"  0%      ";
                            let v = state.drum_volume.min(100) as u16;
                            if v >= 100 {
                                b[0..3].copy_from_slice(b"100");
                            } else if v >= 10 {
                                b[1] = b'0' + ((v / 10) as u8);
                                b[2] = b'0' + ((v % 10) as u8);
                            } else {
                                b[2] = b'0' + (v as u8);
                            }
                            (b"Drum Level", b, GREEN)
                        }
                        _ => (
                            b"Tempo Sync",
                            if state.drum_sync { *b"ON        " } else { *b"OFF       " },
                            if state.drum_sync { GREEN } else { MUTED },
                        ),
                    };
                    if row_bg_changed {
                        lcd_draw_rect(sink, 8, y, 304, 23, row_bg);
                        if is_cur {
                            draw_box_outline(sink, 
                                8,
                                y,
                                304,
                                23,
                                1,
                                if state.param_editing { AMBER } else { CYAN },
                            );
                        }
                        let ktag_opt = match idx {
                            1 => Some(*b"K1"),
                            2 => Some(*b"K2"),
                            4 => Some(*b"K3"),
                            _ => None,
                        };
                        if let Some(ktag) = ktag_opt {
                            lcd_draw_bytes(sink, 14, y + 7, &ktag, AMBER, row_bg, 1);
                        }
                        lcd_draw_bytes(sink, 38, y + 4, name, WHITE, row_bg, 2);
                    } else {
                        lcd_draw_rect(sink, 178, y + 3, 126, 17, row_bg);
                    }
                    let val_col = if is_cur && state.param_editing {
                        AMBER
                    } else if is_cur {
                        CYAN
                    } else {
                        base_col
                    };
                    lcd_draw_bytes(sink, 180, y + 4, &val_txt, val_col, row_bg, 2);
                }
            }
            UiPage::HelpGuide => {
                let p = state.help_page.min(HELP_GUIDE_PAGES - 1);
                let page_changed = redraw_all || state.help_page != prev.help_page;
                let info_changed = p == 4
                    && (state.cpu_pct != prev.cpu_pct
                        || state.global.cpu_mode != prev.global.cpu_mode
                        || state.usb_configured != prev.usb_configured
                        || state.bt_active != prev.bt_active
                        || state.battery_pct != prev.battery_pct
                        || state.battery_charging != prev.battery_charging);
                if page_changed || info_changed {
                    if page_changed {
                        lcd_draw_rect(sink, 8, 34, 304, 184, CARD_BG);
                        draw_box_outline(sink, 8, 34, 304, 184, 1, CYAN);
                    }
                    if p == 4 {
                        if page_changed {
                            lcd_draw_bytes(sink, 16, 42, b"5/5 VERSION & FW INFO ", AMBER, CARD_BG, 2);
                        }
                        let ver = crate::FW_VERSION;
                        let ver_str = crate::FW_VERSION_STR;
                        let cpu_lbl: &[u8] = match state.global.cpu_mode {
                            0 => b"AUTO",
                            1 => b"ECO 528",
                            2 => b"STK 600",
                            3 => b"BST 720",
                            4 => b"TRB 792",
                            _ => b"EXT 864",
                        };
                        let mut l0 = HelpLineBuf::new();
                        l0.push_bytes(b"Firmware : OpenGP150 v");
                        l0.push_bytes(ver_str.as_bytes());

                        let mut l1 = HelpLineBuf::new();
                        l1.push_bytes(b"Release  : ");
                        l1.push_u32(ver[0] as u32);
                        l1.push_bytes(b".");
                        l1.push_u32(ver[1] as u32);
                        l1.push_bytes(b".");
                        l1.push_u32(ver[2] as u32);
                        l1.push_bytes(b" | ");
                        l1.push_channel_from_ver(ver_str.as_bytes());
                        l1.push_bytes(b" | GPL-3.0");

                        let mut l2 = HelpLineBuf::new();
                        l2.push_bytes(b"Target   : GP-150 (i.MX-RT1062)");

                        let mut l3 = HelpLineBuf::new();
                        l3.push_bytes(b"Core/Pkg : Cortex-M7F | HTFW v1 | OGPF");

                        let mut l4 = HelpLineBuf::new();
                        l4.push_bytes(b"Audio    : ");
                        l4.push_u32(state.sample_rate);
                        l4.push_bytes(b" Hz | ");
                        l4.push_u32(crate::AUDIO_BLOCK_SAMPLES as u32);
                        l4.push_bytes(b"-smp SAI1 TDM");

                        let mut l5 = HelpLineBuf::new();
                        l5.push_bytes(b"CPU Mode : ");
                        l5.push_bytes(cpu_lbl);
                        l5.push_bytes(b" | Load ");
                        l5.push_u32(state.cpu_pct as u32);
                        l5.push_bytes(b"%");

                        let mut l6 = HelpLineBuf::new();
                        l6.push_bytes(b"Status   : USB:");
                        l6.push_bytes(if state.usb_configured { b"ON " } else { b"OFF" });
                        l6.push_bytes(b" BT:");
                        l6.push_bytes(if state.bt_active { b"ON " } else { b"OFF" });
                        l6.push_bytes(b" BAT:");
                        if state.battery_pct <= 100 {
                            l6.push_u32(state.battery_pct as u32);
                            l6.push_bytes(b"%");
                            if state.battery_charging {
                                l6.push_bytes(b"+");
                            }
                        } else {
                            l6.push_bytes(b"--");
                        }

                        let mut l7 = HelpLineBuf::new();
                        l7.push_bytes(b"Source   : github.com/GalangKangin/OpenGP150");

                        let rows: [(bool, &[u8]); 8] = [
                            (page_changed, l0.as_padded()),
                            (page_changed, l1.as_padded()),
                            (page_changed, l2.as_padded()),
                            (page_changed, l3.as_padded()),
                            (page_changed, l4.as_padded()),
                            (page_changed || info_changed, l5.as_padded()),
                            (page_changed || info_changed, l6.as_padded()),
                            (page_changed, l7.as_padded()),
                        ];
                        for (li, (dirty, line)) in rows.iter().enumerate() {
                            if *dirty {
                                let ly = 68 + (li as u16) * 17;
                                let col = if li < 2 { CYAN } else { WHITE };
                                lcd_draw_bytes(sink, 16, ly, line, col, CARD_BG, 1);
                            }
                        }
                    } else {
                        let (ttl, lines): ([u8; 22], [&[u8]; 8]) = match p {
                            1 => (
                                *b"2/5 STOMP DECK & SCENE",
                                [
                                    b"Open Stomp Deck : Press BACK on Home",
                                    b"Cycle FS Mode   : Hold FSA+B in Stomp",
                                    b"  Patch  : Tap A=Pst- / B=Pst+",
                                    b"  Stomp  : Run Stomp Slots 1-2 & MIDI",
                                    b"  Scenes : A=Prev Scn / B=Next Scn",
                                    b"  Hybrid : A=Next Pst / B=Next Scene",
                                    b"Gapless Scenes  : Zero drop + keeps tails",
                                    b"Suite App       : Edit S1-S4 & 12 Maps",
                                ],
                            ),
                            2 => (
                                *b"3/5 3-MIN SDRAM LOOPER",
                                [
                                    b"Open Looper: Hold FSA+B on Home screen",
                                    b"             or Global Menu -> Looper",
                                    b"Exit Looper: Hold FSA+B or press BACK",
                                    b"FS A Tap   : Record -> Play -> Overdub",
                                    b"FS B Tap   : Stop   | FSB Hold: Clear",
                                    b"PARA Push  : Undo last overdub (45s)",
                                    b"K1 / K2 / K3: Pre/PostFX / Level / FB",
                                    b"MIDI CCs   : 60=Rec 61=Stp 62=Und 63=Lv",
                                ],
                            ),
                            3 => (
                                *b"4/5 MIDI, EXP & SYSTEM",
                                [
                                    b"Scenes MIDI : CC#69 (0..3) or Stomp",
                                    b"Any Param   : 12 CC Maps + Learn in App",
                                    b"EXP Pedal   : Global->EXP (draft + SAVE)",
                                    b"EQ Curve    : Global->Global EQ (K1..K3)",
                                    b"BT Audio    : Auto stereo/phase aligned",
                                    b"CPU Mode    : Auto / Eco / Turbo / 864",
                                    b"  EXT 864   : Session-only (safe boot)",
                                    b"USB Update  : Global->DFU + Suite Verify",
                                ],
                            ),
                            _ => (
                                *b"1/5 MAIN & FOOTSWITCH ",
                                [
                                    b"PARA Turn   : Select Block on Chain",
                                    b"PARA Push   : Open Block Parameters",
                                    b"K1 / K2 / K3: Quick Edit 1st 3 Params",
                                    b"EDIT Tap    : Toggle Selected Block",
                                    b"EDIT Hold   : Chain Order / Model Edit",
                                    b"FSA / FSB   : Step Preset- / Preset+",
                                    b"FSA+B Tap   : Toggle Chromatic Tuner",
                                    b"DRUM Tap/Hld: Play / Drum & BPM Menu",
                                ],
                            ),
                        };
                        lcd_draw_bytes(sink, 16, 42, &ttl, AMBER, CARD_BG, 2);
                        for (li, line) in lines.iter().enumerate() {
                            let ly = 68 + (li as u16) * 17;
                            let col = if li < 2 { CYAN } else { WHITE };
                            lcd_draw_bytes(sink, 16, ly, line, col, CARD_BG, 1);
                        }
                    }
                    if page_changed {
                        lcd_draw_rect(sink, 8, 220, 304, 18, BG);
                        lcd_draw_bytes(sink, 16, 224, b"PARA/K1/EDIT:Next Page   BACK:Global", GREEN, BG, 1);
                    }
                }
            }
            UiPage::SetlistDeck => {
                if redraw_all {
                    render_setlist_deck(
                        sink,
                        if state.setlist_now_name.is_empty() { state.preset_name } else { state.setlist_now_name },
                        if state.setlist_preset_idx > 0 { state.setlist_preset_idx } else { state.slot },
                        state.setlist_scene_idx.min(3),
                        state.clock_bpm.max(state.drum_bpm as u16),
                        state.battery_pct,
                        if state.setlist_name.is_empty() { b"Setlist" } else { state.setlist_name },
                        state.setlist_song_idx,
                        state.setlist_song_count.max(1),
                        if state.setlist_next_name.is_empty() { b"(End of Set)" } else { state.setlist_next_name },
                    );
                }
            }
            UiPage::AutoTrimWizard => {
                if redraw_all
                    || state.auto_trim_rem_ms != prev.auto_trim_rem_ms
                    || (state.auto_trim_peak - prev.auto_trim_peak).abs() > 0.002
                    || (state.auto_trim_live_peak - prev.auto_trim_live_peak).abs() > 0.002
                    || state.auto_trim_rec_db != prev.auto_trim_rec_db
                {
                    render_auto_trim_wizard_incremental(
                        sink,
                        redraw_all,
                        state.auto_trim_rem_ms,
                        state.auto_trim_peak,
                        state.auto_trim_live_peak,
                        state.global.input_level_db,
                        state.auto_trim_rec_db,
                    );
                }
            }
            UiPage::SavePrompt => {
                if redraw_all {
                    lcd_draw_rect(sink, 8, 36, 304, 196, CARD_BG);
                    draw_box_outline(sink, 8, 36, 304, 196, 1, CYAN);
                    lcd_draw_bytes(sink, 16, 46, b"SAVE / RENAME PRESET", AMBER, CARD_BG, 2);
                    lcd_draw_bytes(sink, 176, 78, b"(K2:Slot)", MUTED, CARD_BG, 1);
                    lcd_draw_bytes(sink, 16, 156, b"PARA Turn / K3 : Change Character", MUTED, CARD_BG, 1);
                    lcd_draw_bytes(sink, 16, 172, b"PARA Push / K1 : Move Cursor", MUTED, CARD_BG, 1);
                    lcd_draw_bytes(sink, 16, 188, b"K2             : Target Slot", MUTED, CARD_BG, 1);
                    lcd_draw_bytes(sink, 16, 208, b"SAVE:Confirm Save     BACK:Cancel", GREEN, CARD_BG, 1);
                }

                if redraw_all || state.slot != prev.slot {
                    let mut slot_line = *b"SLOT: P001";
                    format_u16_pad(crate::normalize_preset_slot(state.slot), &mut slot_line[7..10], 3);
                    lcd_draw_bytes(sink, 16, 74, &slot_line, CYAN, CARD_BG, 2);
                }

                let cur = (state.save_cursor as usize).min(15);
                let prev_cur = (prev.save_cursor as usize).min(15);
                for i in 0..16usize {
                    let active = i == cur;
                    let was_active = !redraw_all && i == prev_cur;
                    if redraw_all || active != was_active || state.save_name[i] != prev.save_name[i] {
                        let cx = 16 + (i as u16) * 18;
                        let cy = 106u16;
                        let cell_bg = if active { EDIT_BG } else { ROW_SEL_BG };
                        lcd_draw_rect(sink, cx, cy, 17, 30, cell_bg);
                        if active {
                            draw_box_outline(sink, cx, cy, 17, 30, 1, AMBER);
                        }
                        let raw = state.save_name[i];
                        let ch = if (0x20..=0x7E).contains(&raw) { raw } else { b' ' };
                        lcd_draw_bytes(sink, 
                            cx + 3,
                            cy + 7,
                            &[ch],
                            if active { AMBER } else { WHITE },
                            cell_bg,
                            2,
                        );
                    }
                }
            }
        }

        if let Some(toast) = state.mode_toast {
            lcd_draw_rect(sink, 72, 102, 176, 36, rgb565(18, 22, 28));
            draw_box_outline(sink, 72, 102, 176, 36, 2, AMBER);
            let tx = 160u16.saturating_sub((toast.len() as u16 * 12) / 2);
            lcd_draw_bytes(sink, tx, 113, toast, AMBER, rgb565(18, 22, 28), 2);
        }

        cache.prev = Some(cur_snap);
    }
}

fn fmt_bool_8(v: bool) -> [u8; 8] {
    if v { *b"ON      " } else { *b"OFF     " }
}

fn fmt_i32_8(v: i32) -> [u8; 8] {
    let mut b = [b' '; 8];
    format_i32_right(v, &mut b[..6]);
    b
}

struct HelpLineBuf {
    buf: [u8; 46],
    len: usize,
}

impl HelpLineBuf {
    const fn new() -> Self {
        Self {
            buf: [b' '; 46],
            len: 0,
        }
    }

    fn push_bytes(&mut self, s: &[u8]) {
        for &b in s {
            if self.len >= self.buf.len() {
                break;
            }
            self.buf[self.len] = b;
            self.len += 1;
        }
    }

    fn push_u32(&mut self, mut v: u32) {
        let mut digits = [b'0'; 10];
        let mut n = 0usize;
        loop {
            digits[n] = b'0' + (v % 10) as u8;
            v /= 10;
            n += 1;
            if v == 0 {
                break;
            }
        }
        while n > 0 {
            n -= 1;
            self.push_bytes(&[digits[n]]);
        }
    }

    fn push_channel_from_ver(&mut self, ver: &[u8]) {
        if let Some(pos) = find_subslice(ver, b"-hotfix") {
            self.push_bytes(b"Hotfix");
            let rest = &ver[pos + 7..];
            let digits_start = rest.iter().position(|b| b.is_ascii_digit());
            if let Some(ds) = digits_start {
                self.push_bytes(b" ");
                for &b in &rest[ds..] {
                    if !b.is_ascii_digit() {
                        break;
                    }
                    self.push_bytes(&[b]);
                }
            }
        } else if find_subslice(ver, b"-alpha").is_some() {
            self.push_bytes(b"Alpha");
        } else if find_subslice(ver, b"-beta").is_some() {
            self.push_bytes(b"Beta");
        } else if find_subslice(ver, b"-rc").is_some() {
            self.push_bytes(b"RC");
        } else {
            self.push_bytes(b"Stable");
        }
    }

    fn as_padded(&self) -> &[u8] {
        &self.buf
    }
}

fn find_subslice(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    if needle.is_empty() || haystack.len() < needle.len() {
        return None;
    }
    haystack.windows(needle.len()).position(|w| w.eq_ignore_ascii_case(needle))
}

/// Renders the high-contrast 320x240 Setlist & Song Mode LCD view with zero clipping.
#[allow(clippy::too_many_arguments)]
pub fn render_setlist_deck<S: LcdSink>(
    sink: &mut S,
    song_name: &[u8],
    preset_slot: u16,
    active_scene: u8,
    bpm: u16,
    battery_pct: u8,
    setlist_name: &[u8],
    song_idx: u8,
    song_count: u8,
    next_song_name: &[u8],
) {
    const BG: u16 = rgb565(8, 8, 10);
    const TOP_BG: u16 = rgb565(20, 21, 24);
    const CARD_BG: u16 = rgb565(28, 30, 34);
    const ROW_SEL_BG: u16 = rgb565(38, 42, 50);
    const BORDER: u16 = rgb565(42, 45, 52);
    const TEXT: u16 = rgb565(242, 244, 248);
    const MUTED: u16 = rgb565(138, 144, 156);
    const CYAN: u16 = rgb565(41, 182, 246);
    const GREEN: u16 = rgb565(67, 209, 88);
    const AMBER: u16 = rgb565(232, 197, 71);
    lcd_draw_rect(sink, 0, 0, 320, 240, BG);
    lcd_draw_rect(sink, 0, 0, 320, 26, TOP_BG);
    lcd_draw_rect(sink, 0, 26, 320, 1, CYAN);

    // Top bar: Setlist name | Song idx/count | BPM | Battery
    let sl_len = setlist_name.iter().position(|&b| b == 0).unwrap_or(setlist_name.len()).min(14);
    lcd_draw_bytes(sink, 6, 6, &setlist_name[..sl_len], CYAN, TOP_BG, 2);

    let mut pos_buf = *b"01/04";
    format_u16_pad((song_idx as u16) + 1, &mut pos_buf[0..2], 2);
    format_u16_pad(song_count.max(1) as u16, &mut pos_buf[3..5], 2);
    lcd_draw_bytes(sink, 184, 9, &pos_buf, AMBER, TOP_BG, 1);

    let mut bpm_buf = *b"120BPM";
    format_u16_pad(bpm.clamp(40, 300), &mut bpm_buf[0..3], 3);
    lcd_draw_bytes(sink, 226, 9, &bpm_buf, TEXT, TOP_BG, 1);

    let mut bat_buf = *b"    ";
    let bp = battery_pct.min(100);
    if bp >= 100 {
        bat_buf = *b"100%";
    } else if bp >= 10 {
        bat_buf[1] = b'0' + (bp / 10);
        bat_buf[2] = b'0' + (bp % 10);
        bat_buf[3] = b'%';
    } else {
        bat_buf[2] = b'0' + bp;
        bat_buf[3] = b'%';
    }
    lcd_draw_bytes(sink, 280, 9, &bat_buf, GREEN, TOP_BG, 1);

    // Main song card
    lcd_draw_rect(sink, 10, 40, 300, 134, CARD_BG);
    draw_box_outline(sink, 10, 40, 300, 134, 1, BORDER);
    lcd_draw_bytes(sink, 20, 52, b"NOW PLAYING", MUTED, CARD_BG, 1);

    let s_end = song_name.iter().position(|&b| b == 0).unwrap_or(song_name.len()).min(16);
    let s_slice = if s_end == 0 { b"Untitled" as &[u8] } else { &song_name[..s_end] };
    lcd_draw_bytes(sink, 20, 74, s_slice, TEXT, CARD_BG, 2);

    // Preset & Scene pills (centered cleanly inside 110x32 boxes)
    lcd_draw_rect(sink, 20, 122, 110, 32, ROW_SEL_BG);
    draw_box_outline(sink, 20, 122, 110, 32, 1, CYAN);
    let mut p_buf = *b"P001";
    format_u16_pad(crate::normalize_preset_slot(preset_slot), &mut p_buf[1..4], 3);
    lcd_draw_bytes(sink, 51, 130, &p_buf, CYAN, ROW_SEL_BG, 2);

    lcd_draw_rect(sink, 144, 122, 110, 32, ROW_SEL_BG);
    draw_box_outline(sink, 144, 122, 110, 32, 1, AMBER);
    let mut sc_buf = *b"SCENE 1";
    sc_buf[6] = b'1' + (active_scene.min(3));
    lcd_draw_bytes(sink, 158, 130, &sc_buf, AMBER, ROW_SEL_BG, 2);

    // Next-song preview bar
    lcd_draw_rect(sink, 10, 184, 300, 26, ROW_SEL_BG);
    lcd_draw_bytes(sink, 18, 193, b"NEXT:", CYAN, ROW_SEL_BG, 1);
    let n_end = next_song_name.iter().position(|&b| b == 0).unwrap_or(next_song_name.len()).min(24);
    lcd_draw_bytes(sink, 58, 193, &next_song_name[..n_end], TEXT, ROW_SEL_BG, 1);

    // Footer hints
    lcd_draw_bytes(sink, 12, 220, b"[A] PREV SONG", MUTED, BG, 1);
    lcd_draw_bytes(sink, 124, 220, b"[HOLD B] MODE", AMBER, BG, 1);
    lcd_draw_bytes(sink, 228, 220, b"[B] NEXT SONG", GREEN, BG, 1);
}

/// Renders the 5-second "Strum Hard" Gain Calibration screen (320x240, dB-scaled meter).
pub fn render_auto_trim_wizard<S: LcdSink>(
    sink: &mut S,
    remaining_ms: u16,
    peak_linear: f32,
    live_linear: f32,
    current_trim_db: i8,
    recommended_trim_db: i8,
) {
    render_auto_trim_wizard_incremental(
        sink,
        true,
        remaining_ms,
        peak_linear,
        live_linear,
        current_trim_db,
        recommended_trim_db,
    );
}

/// Incremental Gain Calibration renderer: draws static chrome only when `redraw_all == true`,
/// updating strictly dynamic meter/countdown/readout regions on subsequent frames.
pub fn render_auto_trim_wizard_incremental<S: LcdSink>(
    sink: &mut S,
    redraw_all: bool,
    remaining_ms: u16,
    peak_linear: f32,
    live_linear: f32,
    current_trim_db: i8,
    recommended_trim_db: i8,
) {
    const BG: u16 = rgb565(8, 8, 10);
    const TOP_BG: u16 = rgb565(20, 21, 24);
    const CARD_BG: u16 = rgb565(28, 30, 34);
    const ROW_SEL_BG: u16 = rgb565(38, 42, 50);
    const BORDER: u16 = rgb565(42, 45, 52);
    const TEXT: u16 = rgb565(242, 244, 248);
    const MUTED: u16 = rgb565(138, 144, 156);
    const CYAN: u16 = rgb565(41, 182, 246);
    const GREEN: u16 = rgb565(67, 209, 88);
    const AMBER: u16 = rgb565(232, 197, 71);
    const RED: u16 = rgb565(229, 57, 53);

    fn lin_to_db(x: f32) -> f32 {
        if !x.is_finite() || x <= 1.0e-5 {
            return -96.0;
        }
        let v = x.clamp(1.0e-5, 4.0);
        let bits = v.to_bits();
        let exp = ((bits >> 23) & 0xFF) as i32 - 127;
        let m = f32::from_bits((bits & 0x007F_FFFF) | 0x3F80_0000);
        let t = (m - 1.0) / (m + 1.0);
        let t2 = t * t;
        let log2_v = exp as f32 + t * (2.885_39 + t2 * (0.961_796_7 + 0.577_078 * t2));
        log2_v * 6.020_6
    }

    if redraw_all {
        lcd_draw_rect(sink, 0, 0, 320, 240, BG);
        lcd_draw_rect(sink, 0, 0, 320, 26, TOP_BG);
        lcd_draw_rect(sink, 0, 26, 320, 1, CYAN);
        lcd_draw_bytes(sink, 10, 6, b"GAIN CALIBRATION", CYAN, TOP_BG, 2);

        lcd_draw_rect(sink, 10, 38, 300, 162, CARD_BG);
        draw_box_outline(sink, 10, 38, 300, 162, 1, BORDER);
        lcd_draw_bytes(sink, 24, 108, b"RAW GUITAR (TARGET -6 dBFS)", MUTED, CARD_BG, 1);
        lcd_draw_bytes(sink, 242, 146, b"-6dB", TEXT, CARD_BG, 1);
        lcd_draw_bytes(sink, 24, 169, b"CURRENT:", MUTED, CARD_BG, 1);
        lcd_draw_bytes(sink, 166, 169, b"APPLY:", MUTED, CARD_BG, 1);
        lcd_draw_bytes(sink, 16, 214, b"[PARA PUSH] APPLY GAIN   [BACK] CANCEL", CYAN, BG, 1);
    }

    let done = remaining_ms == 0;
    let headline: &[u8] = if done { b"CALIBRATION READY" } else { b"STRUM HARD NOW!" };
    lcd_draw_rect(sink, 24, 50, 210, 16, CARD_BG);
    lcd_draw_bytes(sink, 24, 50, headline, if done { GREEN } else { AMBER }, CARD_BG, 2);

    // Countdown progress bar (5000 ms total)
    let elapsed_frac = (1.0 - (remaining_ms.min(5000) as f32) / 5000.0).clamp(0.0, 1.0);
    let fill_w = (272.0 * elapsed_frac) as u16;
    if fill_w > 0 {
        lcd_draw_rect(sink, 24, 78, fill_w, 10, if done { GREEN } else { CYAN });
    }
    if fill_w < 272 {
        lcd_draw_rect(sink, 24 + fill_w, 78, 272 - fill_w, 10, ROW_SEL_BG);
    }
    let mut t_buf = *b"0.0s left";
    let secs = remaining_ms / 1000;
    let tenths = (remaining_ms % 1000) / 100;
    t_buf[0] = b'0' + (secs.min(9) as u8);
    t_buf[2] = b'0' + (tenths.min(9) as u8);
    lcd_draw_bytes(sink, 232, 93, &t_buf, MUTED, CARD_BG, 1);

    // dB-scaled raw guitar ADC meter (-60..0 dBFS; -6 dBFS target sits at 90% width = 245 px)
    let live_db = lin_to_db(live_linear);
    let pk_db = lin_to_db(peak_linear);
    let live_frac = ((live_db + 60.0) / 60.0).clamp(0.0, 1.0);
    let pk_frac = ((pk_db + 60.0) / 60.0).clamp(0.0, 1.0);
    lcd_draw_rect(sink, 24, 119, 272, 3, CARD_BG);
    lcd_draw_rect(sink, 24, 142, 272, 3, CARD_BG);
    let live_w = (272.0 * live_frac) as u16;
    let bar_col = if pk_db >= -1.5 {
        RED
    } else if pk_db >= -18.0 {
        GREEN
    } else {
        AMBER
    };
    if live_w > 0 {
        lcd_draw_rect(sink, 24, 122, live_w, 20, bar_col);
    }
    if live_w < 272 {
        lcd_draw_rect(sink, 24 + live_w, 122, 272 - live_w, 20, ROW_SEL_BG);
    }
    let pk_x = 24 + (270.0 * pk_frac) as u16;
    if pk_frac > 0.01 {
        lcd_draw_rect(sink, pk_x, 121, 2, 22, AMBER);
    }
    // -6 dBFS marker tick (90% of -60..0 dB scale = 245 px)
    lcd_draw_rect(sink, 24 + 245, 119, 2, 26, TEXT);

    // Numeric peak readout
    let mut pk_buf = *b"PK:-00dB";
    if peak_linear < 0.001 {
        pk_buf = *b"PK: <-60";
    } else {
        let mut d_buf = *b"+00dB";
        let di = if pk_db >= 0.0 {
            (pk_db + 0.5) as i8
        } else {
            (pk_db - 0.5) as i8
        };
        format_signed_db(di, &mut d_buf);
        pk_buf[3..8].copy_from_slice(&d_buf);
    }
    lcd_draw_bytes(sink, 24, 146, &pk_buf, AMBER, CARD_BG, 1);

    // Current vs recommended gain readout
    let mut cur_buf = *b"+00dB";
    format_signed_db(current_trim_db, &mut cur_buf);
    lcd_draw_bytes(sink, 80, 166, &cur_buf, TEXT, CARD_BG, 2);

    let mut rec_buf = *b"+00dB";
    format_signed_db(recommended_trim_db, &mut rec_buf);
    lcd_draw_bytes(sink, 212, 166, &rec_buf, GREEN, CARD_BG, 2);
}

fn format_signed_db(db: i8, out: &mut [u8; 5]) {
    let clamped = db.clamp(-99, 99);
    out[0] = if clamped < 0 { b'-' } else { b'+' };
    let mag = clamped.unsigned_abs();
    out[1] = b'0' + (mag / 10);
    out[2] = b'0' + (mag % 10);
    out[3] = b'd';
    out[4] = b'B';
}
