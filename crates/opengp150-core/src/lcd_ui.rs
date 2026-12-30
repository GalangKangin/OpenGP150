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
pub fn aa_font_for_scale(scale: u8) -> &'static crate::lcd_fonts::AaFont {
    if scale >= 3 {
        &crate::lcd_fonts::FONT_AA_LARGE
    } else if scale == 2 {
        &crate::lcd_fonts::FONT_AA_MEDIUM
    } else {
        &crate::lcd_fonts::FONT_AA_SMALL
    }
}

/// Measures the exact rendered pixel width of proportional 4-bit AA Inter text for `scale`.
#[inline]
pub fn measure_aa_text_width(bytes: &[u8], scale: u8) -> u16 {
    aa_font_for_scale(scale).measure_width(bytes)
}

/// Renders smooth 4-bit grayscale alpha proportional Inter text blended over `bg`,
/// coalescing same-color horizontal spans via `sink.fill_solid` (fast on ST7789V SPI,
/// zero DTCM/OCRAM overhead, clipped cleanly to `320x240`).
pub fn lcd_draw_aa_text<S: LcdSink>(
    sink: &mut S,
    mut x: u16,
    y: u16,
    bytes: &[u8],
    fg: u16,
    bg: u16,
    scale: u8,
) {
    if y >= LCD_HEIGHT {
        return;
    }
    let font = aa_font_for_scale(scale);
    let max_h = (font.line_height as u16).min(LCD_HEIGHT - y);
    for &b in bytes {
        if x >= LCD_WIDTH {
            break;
        }
        let g = font.glyph(b);
        let adv = (g.advance as u16).min(LCD_WIDTH - x);
        if adv == 0 {
            continue;
        }
        // Fast path for empty glyphs (e.g. space).
        if g.width == 0 || g.height == 0 {
            sink.fill_solid(x, y, x + adv - 1, y + max_h - 1, bg);
            x += adv;
            continue;
        }
        let gx0 = x as i32 + g.x_off as i32;
        let gy0 = g.y_off as i32;
        let gw = g.width as i32;
        let gh = g.height as i32;
        let row_end = max_h as i32;
        let cell_x1 = (x + adv) as i32;

        for row in 0..row_end {
            let py = y + row as u16;
            let in_glyph_y = row >= gy0 && row < gy0 + gh;
            if !in_glyph_y {
                sink.fill_solid(x, py, x + adv - 1, py, bg);
                continue;
            }
            let sy = (row - gy0) as usize;
            let mut run_x0 = x as i32;
            let mut run_col = bg;
            for px in (x as i32)..cell_x1 {
                let col = if px >= gx0 && px < gx0 + gw {
                    let sx = (px - gx0) as usize;
                    let a = font.alpha_at(g, sx, sy);
                    if a == 0 {
                        bg
                    } else if a >= 250 {
                        fg
                    } else {
                        blend_rgb565(bg, fg, a)
                    }
                } else {
                    bg
                };
                if px == run_x0 {
                    run_col = col;
                } else if col != run_col {
                    sink.fill_solid(run_x0 as u16, py, (px - 1) as u16, py, run_col);
                    run_x0 = px;
                    run_col = col;
                }
            }
            sink.fill_solid(run_x0 as u16, py, (cell_x1 - 1) as u16, py, run_col);
        }
        x += adv;
    }
}

#[inline]
fn lcd_draw_bytes<S: LcdSink>(sink: &mut S, x: u16, y: u16, bytes: &[u8], fg: u16, bg: u16, scale: u8) {
    lcd_draw_aa_text(sink, x, y, bytes, fg, bg, scale);
}

/// Active on-device LCD page.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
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
    CustomMain,
    QuickKnobMenu,
}

pub const GLOBAL_MENU_ITEMS: usize = 41;
pub const GLOBAL_CATEGORY_COUNT: usize = 6;
pub const GLOBAL_EQ_MENU_ITEMS: usize = 18;
pub const QUICK_KNOB_MENU_ITEMS: usize = 12;
pub const EXP_MENU_ITEMS: usize = 17;
pub const DRUM_MENU_ITEMS: usize = 6;
pub const HELP_GUIDE_PAGES: u8 = 5;

/// Canonical 6-category partition of all 41 `GLOBAL_MENU_ITEMS` indices (`0..41`).
pub const GLOBAL_CAT_AUDIO: &[u8] = &[1, 23, 2, 3, 14, 29, 30, 31, 4, 5, 6, 12];
pub const GLOBAL_CAT_CALIB: &[u8] = &[0, 27];
pub const GLOBAL_CAT_MIDI_EXP: &[u8] = &[9, 10, 11, 19, 20, 13, 18, 35, 36, 37, 38, 39, 40];
pub const GLOBAL_CAT_ENGINE: &[u8] = &[16, 22, 21];
pub const GLOBAL_CAT_LOOPER: &[u8] = &[24];
pub const GLOBAL_CAT_SYSTEM: &[u8] = &[17, 32, 33, 34, 7, 8, 15, 25, 26, 28];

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
    let mut rows: [(u8, bool); 24] = [(0, false); 24];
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

fn build_global_subpage_rows(cat: u8, cur_item_pos: usize, out: &mut [(u8, bool); 24]) -> (usize, usize) {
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
            // MIDI/EXP: 9, 10, 11, 19, 20 | 13, 18, 35..=40 (Enabled Modes + Hybrid Layout)
            push(4, true);
            for p in 0..5 { push(p, false); }
            push(5, true);
            for p in 5..13 { push(p, false); }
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
            // SYSTEM: 17, 32, 33, 7, 8 | 15 | 25, 26, 28
            push(8, true);
            for p in 0..5 { push(p, false); }
            push(9, true);
            push(5, false);
            push(10, true);
            for p in 6..9 { push(p, false); }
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

/// Shared layout constants for FSSD (`StompGig`) and Home Rig View (`Home`).
pub const TOP_METER_Y: u16 = 0;
pub const TOP_METER_H: u16 = 4;
pub const FSSD_HEADER_Y: u16 = 4;
pub const FSSD_HEADER_H: u16 = 18;
pub const FSSD_TILES_Y: u16 = 25;
pub const FSSD_TILES_BOTTOM: u16 = 173; // 2 rows of 72px + 4px gap (25..172)
pub const HOME_HEADER_Y: u16 = 0;
pub const HOME_HEADER_H: u16 = 26;
pub const HOME_CHAIN_Y: u16 = 34;
pub const HOME_SUBTITLE_Y: u16 = 136;
pub const HOME_SUBTITLE_H: u16 = 27;
pub const HOME_BOTTOM_Y: u16 = 169;
pub const HOME_BOTTOM_H: u16 = 71; // 169..239
pub const QUICK_DOCK_Y: u16 = 177;
pub const QUICK_DOCK_H: u16 = 63; // 177..239

/// Tracks the active main screen (`Home` Rig View default vs `StompGig` Simplified/FSSD)
/// and explicit return-screen stack so exiting any overlay/modal screen (`Tuner`, `Looper`,
/// `DrumMenu`, `GlobalMenu`, `HelpGuide`, etc.) restores the originating screen reliably.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LcdNavState {
    pub main_view: UiPage,
    pub return_screen: UiPage,
    pub tuner_return: UiPage,
}

impl LcdNavState {
    pub const fn new(startup_view: u8) -> Self {
        let mv = match startup_view {
            crate::STARTUP_VIEW_SIMPLIFIED => UiPage::StompGig,
            crate::STARTUP_VIEW_CUSTOM => UiPage::CustomMain,
            _ => UiPage::Home,
        };
        Self {
            main_view: mv,
            return_screen: mv,
            tuner_return: mv,
        }
    }

    /// Boot-time main view resolution: Stomp Mode (`footswitch_mode == 1`) always boots to
    /// Full-Screen Stomp Deck (`StompGig`) unless `STARTUP_VIEW_CUSTOM` is explicitly selected.
    pub const fn new_for_boot(startup_view: u8, footswitch_mode: u8) -> Self {
        if footswitch_mode == 1 && startup_view != crate::STARTUP_VIEW_CUSTOM {
            Self {
                main_view: UiPage::StompGig,
                return_screen: UiPage::StompGig,
                tuner_return: UiPage::StompGig,
            }
        } else {
            Self::new(startup_view)
        }
    }

    #[inline]
    pub const fn is_main(page: UiPage) -> bool {
        matches!(page, UiPage::StompGig | UiPage::Home | UiPage::CustomMain)
    }

    /// Enter Home Rig View / config from `StompGig` (FSSD) or `CustomMain` via PARA/EDIT click.
    /// Locks `main_view` to `from_page` so pressing BACK from Home always returns cleanly.
    pub fn enter_home_from(&mut self, from_page: UiPage) -> UiPage {
        if matches!(from_page, UiPage::StompGig | UiPage::CustomMain) {
            self.main_view = from_page;
            self.return_screen = from_page;
        }
        UiPage::Home
    }

    /// Resolve pressing BACK while on `UiPage::Home`.
    /// Returns `Some(StompGig | CustomMain)` when returning to FSSD/Custom or while in Stomp Mode
    /// (`footswitch_mode == 1`), or `None` to remain cleanly on `Home`.
    pub fn back_from_home(&mut self, footswitch_mode: u8) -> Option<UiPage> {
        if matches!(self.main_view, UiPage::StompGig | UiPage::CustomMain) {
            self.return_screen = self.main_view;
            self.tuner_return = self.main_view;
            Some(self.main_view)
        } else if footswitch_mode == 1 {
            self.set_main_view(UiPage::StompGig);
            Some(UiPage::StompGig)
        } else {
            None
        }
    }

    /// Synchronize `main_view` / return stack whenever footswitch mode switches the active page.
    pub fn sync_main_page(&mut self, page: UiPage) {
        if Self::is_main(page) {
            self.set_main_view(page);
        }
    }

    /// Record entering an overlay/modal screen (`Looper`, `DrumMenu`, `GlobalMenu`, `HelpGuide`,
    /// `SavePrompt`, `EditChain`, `BlockParams`). Preserves original `return_screen` across nested overlays.
    pub fn record_enter_overlay(&mut self, from_page: UiPage) {
        if Self::is_main(from_page) {
            self.return_screen = from_page;
        }
    }

    /// Record entering Tuner overlay from any screen (saves exact screen including `Home` inside `FSSD -> EDIT -> Home`).
    pub fn record_enter_tuner(&mut self, from_page: UiPage) {
        if Self::is_main(from_page) {
            self.tuner_return = from_page;
            self.return_screen = from_page;
        } else {
            self.tuner_return = self.return_screen;
        }
    }

    /// Screen to restore when exiting Tuner.
    #[inline]
    pub const fn pop_tuner_return(&self) -> UiPage {
        self.tuner_return
    }

    /// Screen to restore when exiting an overlay screen.
    #[inline]
    pub const fn pop_return_screen(&self) -> UiPage {
        self.return_screen
    }

    /// Explicit default/main view switch between `Home` (Rig View) and `StompGig` (Simplified).
    pub fn set_main_view(&mut self, page: UiPage) {
        if Self::is_main(page) {
            self.main_view = page;
            self.return_screen = page;
            self.tuner_return = page;
        }
    }
}

/// Compact descriptor for one column in the unified 3-column bar-block quick knob dock.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct QuickKnobView {
    pub label: [u8; 12],
    pub label_len: u8,
    pub value: [u8; 10],
    pub value_len: u8,
    pub pct: u8,
    pub accent_amber: bool,
}

impl QuickKnobView {
    pub const EMPTY: Self = Self {
        label: [b' '; 12],
        label_len: 0,
        value: [b' '; 10],
        value_len: 0,
        pct: 0,
        accent_amber: false,
    };

    pub fn new(label: &[u8], value: &[u8], pct: u8, accent_amber: bool) -> Self {
        let mut lbl = [b' '; 12];
        let ll = label.len().min(12);
        lbl[..ll].copy_from_slice(&label[..ll]);
        let mut val = [b' '; 10];
        let vl = value.len().min(10);
        val[..vl].copy_from_slice(&value[..vl]);
        Self {
            label: lbl,
            label_len: ll as u8,
            value: val,
            value_len: vl as u8,
            pct: pct.min(100),
            accent_amber,
        }
    }
}

/// Locates the Gain knob target on FSSD:
/// 1. First non-empty `NAM` (3) or `AMP` (4) block with a `"Gain"` param.
/// 2. Else first non-empty `DST` (2) block with a `"Gain"` or `"Drive"` param.
/// 3. Else `None` (caller falls back to `GlobalSettings.input_level_db`).
pub fn find_fssd_gain_target(effect_ids: &[u32; 12]) -> Option<(usize, usize, &'static str)> {
    for &want_cat in &[3usize, 4usize] {
        for (slot, &eid) in effect_ids.iter().enumerate() {
            if crate::is_effect_empty(eid) || crate::effect_category_from_id(eid, slot) != want_cat {
                continue;
            }
            for (di, d) in crate::effect_param_descs(eid, slot).iter().enumerate() {
                if d.name.eq_ignore_ascii_case("Gain") {
                    return Some((slot, di, "Gain"));
                }
            }
        }
    }
    for (slot, &eid) in effect_ids.iter().enumerate() {
        if crate::is_effect_empty(eid) || crate::effect_category_from_id(eid, slot) != 2 {
            continue;
        }
        for (di, d) in crate::effect_param_descs(eid, slot).iter().enumerate() {
            if d.name.eq_ignore_ascii_case("Gain") || d.name.eq_ignore_ascii_case("Drive") {
                return Some((slot, di, d.name));
            }
        }
    }
    None
}

fn fmt_u16_trimmed(val: u16, suffix: &[u8], out: &mut [u8; 10]) -> usize {
    let mut digits = [b' '; 5];
    let mut v = val;
    let mut n = 0usize;
    if v == 0 {
        digits[0] = b'0';
        n = 1;
    } else {
        while v > 0 && n < digits.len() {
            digits[n] = b'0' + (v % 10) as u8;
            v /= 10;
            n += 1;
        }
        digits[..n].reverse();
    }
    let mut pos = 0usize;
    for &d in &digits[..n] {
        if pos < out.len() {
            out[pos] = d;
            pos += 1;
        }
    }
    for &s in suffix {
        if pos < out.len() {
            out[pos] = s;
            pos += 1;
        }
    }
    pos
}

fn fmt_i8_db_trimmed(db: i8, out: &mut [u8; 10]) -> usize {
    let mut pos = 0usize;
    let mag = if db < 0 {
        out[pos] = b'-';
        pos += 1;
        (-db) as u16
    } else if db > 0 {
        out[pos] = b'+';
        pos += 1;
        db as u16
    } else {
        0
    };
    let mut tail = [b' '; 10];
    let n = fmt_u16_trimmed(mag, b"dB", &mut tail);
    let take = n.min(out.len().saturating_sub(pos));
    out[pos..pos + take].copy_from_slice(&tail[..take]);
    pos + take
}

/// Resolved live target for any of the 20 customizable quick-knob IDs (`0..=19`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum QuickKnobTarget {
    OutputVol,
    Bpm,
    InputDb,
    SlotParam { slot: usize, desc_idx: usize },
    Absent,
}

fn find_cat_param(effect_ids: &[u32; 12], cats: &[usize], names: &[&str]) -> Option<(usize, usize)> {
    for &want_cat in cats {
        for (slot, &eid) in effect_ids.iter().enumerate() {
            if crate::is_effect_empty(eid) || crate::effect_category_from_id(eid, slot) != want_cat {
                continue;
            }
            let descs = crate::effect_param_descs(eid, slot);
            for want_name in names {
                for (di, d) in descs.iter().enumerate() {
                    if d.name.eq_ignore_ascii_case(want_name) {
                        return Some((slot, di));
                    }
                }
            }
        }
    }
    None
}

fn short_cat_tag(cat: usize) -> &'static [u8] {
    match cat {
        0 => b"CMP",
        1 => b"WAH",
        2 => b"DST",
        3 => b"NAM",
        4 => b"AMP",
        5 => b"NR",
        6 => b"CAB",
        7 => b"EQ",
        8 => b"MOD",
        9 => b"DLY",
        10 => b"RVB",
        11 => b"VOL",
        _ => b"FX",
    }
}

fn fmt_slot_param_label(cat: usize, desc_name: &str, out: &mut [u8; 12]) -> usize {
    let prefix = short_cat_tag(cat);
    let mut n = 0usize;
    for &b in prefix {
        if n < out.len() {
            out[n] = b;
            n += 1;
        }
    }
    if n < out.len() {
        out[n] = b':';
        n += 1;
    }
    for &b in desc_name.as_bytes() {
        if n >= out.len() {
            break;
        }
        out[n] = b;
        n += 1;
    }
    n
}

/// Returns true when quick-knob target ID `id` (`0..=235`) is valid for the active preset.
/// Smart/global targets (`0..=19`) are always valid; direct targets (`20..=235`) require a
/// non-empty slot and an in-range parameter index.
pub fn is_valid_quick_knob_target(id: u8, effect_ids: &[u32; 12]) -> bool {
    if id < crate::QK_DIRECT_BASE {
        return true;
    }
    if let Some((slot, p_idx)) = crate::qk_decode_slot_param(id) {
        let eid = effect_ids[slot];
        return !crate::is_effect_empty(eid) && p_idx < crate::effect_param_descs(eid, slot).len();
    }
    false
}

/// Steps `cur_id` by `delta` strictly across valid quick-knob targets for the active preset
/// (`0..=19` smart/global targets plus ONLY active direct `slot+param` IDs in `20..=235`).
pub fn step_valid_quick_knob_target(cur_id: u8, delta: i8, effect_ids: &[u32; 12]) -> u8 {
    let total = (crate::QK_DIRECT_MAX as i32) + 1; // 236
    let mut id = (cur_id.min(crate::QK_DIRECT_MAX)) as i32;
    if delta == 0 {
        return id as u8;
    }
    let dir = if delta > 0 { 1i32 } else { -1i32 };
    let steps = (delta as i32).abs();
    for _ in 0..steps {
        for _ in 0..total {
            id = (id + dir).rem_euclid(total);
            if is_valid_quick_knob_target(id as u8, effect_ids) {
                break;
            }
        }
    }
    id as u8
}

/// Formats any quick-knob target ID (`0..=235`) into a crisp `<= 10`-byte label without
/// clamping direct IDs to `19` (`Blk P6`).
pub fn format_quick_knob_menu_label(
    id: u8,
    effect_ids: &[u32; 12],
    selected_block: usize,
    out: &mut [u8; 10],
) -> usize {
    *out = [b' '; 10];
    let tid = id as usize;
    if tid < crate::QK_BLOCK_P1 as usize {
        let s = crate::QUICK_KNOB_SHORT_LABELS[tid];
        let n = s.iter().rposition(|&c| c != b' ').map(|p| p + 1).unwrap_or(0).min(out.len());
        out[..n].copy_from_slice(&s[..n]);
        return n;
    }
    if let Some((slot, p_idx)) = crate::qk_decode_slot_param(id) {
        let eid = effect_ids[slot];
        if !crate::is_effect_empty(eid)
            && let Some(desc) = crate::effect_param_descs(eid, slot).get(p_idx)
        {
            let cat = crate::effect_category_from_id(eid, slot);
            let mut n = 0usize;
            for &b in short_cat_tag(cat) {
                if n < out.len() { out[n] = b; n += 1; }
            }
            if n < out.len() { out[n] = b':'; n += 1; }
            for &b in desc.name.as_bytes() {
                if n >= out.len() { break; }
                out[n] = b;
                n += 1;
            }
            return n;
        }
        // Empty slot / unused param fallback: `S{1..12} P{1..18}`
        let mut n = 0usize;
        out[n] = b'S'; n += 1;
        let sl = slot + 1;
        if sl >= 10 { out[n] = b'0' + (sl / 10) as u8; n += 1; }
        out[n] = b'0' + (sl % 10) as u8; n += 1;
        out[n] = b' '; n += 1;
        out[n] = b'P'; n += 1;
        let pm = p_idx + 1;
        if pm >= 10 && n < out.len() { out[n] = b'0' + (pm / 10) as u8; n += 1; }
        if n < out.len() { out[n] = b'0' + (pm % 10) as u8; n += 1; }
        return n;
    }
    // Selected-block smart target `14..=19` (`QK_BLOCK_P1..=QK_BLOCK_P6`)
    if tid <= crate::QK_BLOCK_P6 as usize {
        let p_idx = tid - (crate::QK_BLOCK_P1 as usize);
        let sel = selected_block.min(11);
        let eid = effect_ids[sel];
        if !crate::is_effect_empty(eid)
            && let Some(desc) = crate::effect_param_descs(eid, sel).get(p_idx)
        {
            let mut n = 0usize;
            out[n] = b'P'; n += 1;
            out[n] = b'1' + (p_idx as u8); n += 1;
            out[n] = b':'; n += 1;
            for &b in desc.name.as_bytes() {
                if n >= out.len() { break; }
                out[n] = b;
                n += 1;
            }
            return n;
        }
        let s = crate::QUICK_KNOB_SHORT_LABELS[tid];
        let n = s.iter().rposition(|&c| c != b' ').map(|p| p + 1).unwrap_or(0).min(out.len());
        out[..n].copy_from_slice(&s[..n]);
        return n;
    }
    0
}

/// Resolves any customizable quick-knob target ID (`0..=235`) against the active 12-slot preset.
pub fn resolve_quick_knob_target(
    target_id: u8,
    effect_ids: &[u32; 12],
    selected_block: usize,
) -> QuickKnobTarget {
    if let Some((slot, p_idx)) = crate::qk_decode_slot_param(target_id) {
        let eid = effect_ids[slot];
        if !crate::is_effect_empty(eid) && p_idx < crate::effect_param_descs(eid, slot).len() {
            return QuickKnobTarget::SlotParam { slot, desc_idx: p_idx };
        }
        return QuickKnobTarget::Absent;
    }
    let tid = target_id as usize;
    match tid {
        0 => QuickKnobTarget::OutputVol, // QK_PVOL
        1 => QuickKnobTarget::Bpm,       // QK_BPM
        2 => {
            // QK_GAIN: NAM/AMP Gain -> DST Gain/Drive -> Input dB fallback
            if let Some((slot, desc_idx)) = find_cat_param(effect_ids, &[3, 4], &["Gain"]) {
                QuickKnobTarget::SlotParam { slot, desc_idx }
            } else if let Some((slot, desc_idx)) = find_cat_param(effect_ids, &[2], &["Gain", "Drive"]) {
                QuickKnobTarget::SlotParam { slot, desc_idx }
            } else {
                QuickKnobTarget::InputDb
            }
        }
        3 => QuickKnobTarget::InputDb, // QK_INPUT_DB
        4 => find_cat_param(effect_ids, &[3, 4], &["Level", "Master", "Volume", "Vol"])
            .map(|(slot, desc_idx)| QuickKnobTarget::SlotParam { slot, desc_idx })
            .unwrap_or(QuickKnobTarget::Absent),
        5 => find_cat_param(effect_ids, &[3, 4], &["Bass"])
            .map(|(slot, desc_idx)| QuickKnobTarget::SlotParam { slot, desc_idx })
            .unwrap_or(QuickKnobTarget::Absent),
        6 => find_cat_param(effect_ids, &[3, 4], &["Mid", "Middle"])
            .map(|(slot, desc_idx)| QuickKnobTarget::SlotParam { slot, desc_idx })
            .unwrap_or(QuickKnobTarget::Absent),
        7 => find_cat_param(effect_ids, &[3, 4], &["Treble", "Treb"])
            .map(|(slot, desc_idx)| QuickKnobTarget::SlotParam { slot, desc_idx })
            .unwrap_or(QuickKnobTarget::Absent),
        8 => find_cat_param(effect_ids, &[6], &["Level", "Volume", "Vol", "MicA", "Mix"])
            .map(|(slot, desc_idx)| QuickKnobTarget::SlotParam { slot, desc_idx })
            .unwrap_or(QuickKnobTarget::Absent),
        9 => find_cat_param(effect_ids, &[9], &["Mix"])
            .map(|(slot, desc_idx)| QuickKnobTarget::SlotParam { slot, desc_idx })
            .unwrap_or(QuickKnobTarget::Absent),
        10 => find_cat_param(effect_ids, &[9], &["Time"])
            .map(|(slot, desc_idx)| QuickKnobTarget::SlotParam { slot, desc_idx })
            .unwrap_or(QuickKnobTarget::Absent),
        11 => find_cat_param(effect_ids, &[10], &["Mix"])
            .map(|(slot, desc_idx)| QuickKnobTarget::SlotParam { slot, desc_idx })
            .unwrap_or(QuickKnobTarget::Absent),
        12 => find_cat_param(effect_ids, &[8], &["Mix", "Depth"])
            .map(|(slot, desc_idx)| QuickKnobTarget::SlotParam { slot, desc_idx })
            .unwrap_or(QuickKnobTarget::Absent),
        13 => find_cat_param(effect_ids, &[5], &["Thresh", "Threshold"])
            .map(|(slot, desc_idx)| QuickKnobTarget::SlotParam { slot, desc_idx })
            .unwrap_or(QuickKnobTarget::Absent),
        14..=19 => {
            let slot = selected_block.min(11);
            let eid = effect_ids[slot];
            let p_idx = tid - 14;
            if !crate::is_effect_empty(eid) && p_idx < crate::effect_param_descs(eid, slot).len() {
                QuickKnobTarget::SlotParam { slot, desc_idx: p_idx }
            } else {
                QuickKnobTarget::Absent
            }
        }
        _ => QuickKnobTarget::Absent,
    }
}

/// Builds the 3 customizable quick-knob dock views for either Simplified (`FSSD`) or Edit (`Home Rig`).
#[allow(clippy::too_many_arguments)]
pub fn build_custom_quick_knobs(
    targets: [u8; 3],
    output_vol: u8,
    bpm: u16,
    input_level_db: i8,
    effect_ids: &[u32; 12],
    slot_params: &[[f32; crate::MAX_SLOT_PARAMS]; 12],
    selected_block: usize,
    active_knob_flash: u8,
) -> [QuickKnobView; 3] {
    let mut out = [QuickKnobView::EMPTY; 3];
    for k in 0..3 {
        let tid = targets[k].min(crate::QK_DIRECT_MAX);
        let mut short_buf = [b' '; 12];
        let trimmed_short: &[u8] = if let Some((slot, _p_idx)) = crate::qk_decode_slot_param(tid) {
            let eid = effect_ids[slot];
            let cat = crate::effect_category_from_id(eid, slot);
            let n = if crate::is_effect_empty(eid) {
                let s = b"Empty";
                short_buf[..s.len()].copy_from_slice(s);
                s.len()
            } else {
                let p = short_cat_tag(cat);
                short_buf[..p.len()].copy_from_slice(p);
                p.len()
            };
            &short_buf[..n]
        } else {
            let short_lbl = crate::QUICK_KNOB_SHORT_LABELS[(tid as usize).min(crate::QUICK_KNOB_TARGET_COUNT - 1)];
            let end = short_lbl.iter().rposition(|&c| c != b' ').map(|p| p + 1).unwrap_or(0);
            short_buf[..end].copy_from_slice(&short_lbl[..end]);
            &short_buf[..end]
        };
        let flash = active_knob_flash == (k as u8);
        out[k] = match resolve_quick_knob_target(tid, effect_ids, selected_block) {
            QuickKnobTarget::OutputVol => {
                let vol = output_vol.min(100);
                let mut vbuf = [b' '; 10];
                let vn = fmt_u16_trimmed(vol as u16, b"%", &mut vbuf);
                QuickKnobView::new(b"P-VOL", &vbuf[..vn], vol, flash)
            }
            QuickKnobTarget::Bpm => {
                let b = bpm.clamp(40, 240);
                let mut bbuf = [b' '; 10];
                let bn = fmt_u16_trimmed(b, b"", &mut bbuf);
                let bpct = (((b - 40) as u32) * 100 / 200) as u8;
                QuickKnobView::new(b"BPM", &bbuf[..bn], bpct, flash)
            }
            QuickKnobTarget::InputDb => {
                let mut dbuf = [b' '; 10];
                let dn = fmt_i8_db_trimmed(input_level_db.clamp(-20, 20), &mut dbuf);
                let dpct = (((input_level_db.clamp(-20, 20) as i32 + 20) * 100) / 40) as u8;
                let lbl: &[u8] = if tid == crate::QK_GAIN { b"In dB" } else { trimmed_short };
                QuickKnobView::new(lbl, &dbuf[..dn], dpct, flash || tid == crate::QK_GAIN)
            }
            QuickKnobTarget::SlotParam { slot, desc_idx } => {
                let eid = effect_ids[slot];
                let cat = crate::effect_category_from_id(eid, slot);
                let descs = crate::effect_param_descs(eid, slot);
                if let Some(desc) = descs.get(desc_idx) {
                    let val = read_desc_param_val(desc, eid, slot, &slot_params[slot]);
                    let range = (desc.max - desc.min).max(1.0e-5);
                    let pct = (((val - desc.min) / range).clamp(0.0, 1.0) * 100.0 + 0.5) as u8;
                    let mut tmp = [0u8; 16];
                    let tn = crate::format_param_value(desc, val, cat, &mut tmp);
                    let trimmed = tmp[..tn]
                        .iter()
                        .position(|&c| c != b' ')
                        .map(|s| &tmp[s..tn])
                        .unwrap_or(&tmp[..tn]);
                    let mut lbl_buf = [0u8; 12];
                    let lbl: &[u8] = if tid >= crate::QK_DIRECT_BASE {
                        let ln = fmt_slot_param_label(cat, desc.name, &mut lbl_buf);
                        &lbl_buf[..ln]
                    } else if tid >= crate::QK_BLOCK_P1 || tid == crate::QK_GAIN {
                        desc.name.as_bytes()
                    } else {
                        trimmed_short
                    };
                    let amber = flash || is_gain_or_drive_name(desc.name.as_bytes()) || tid == crate::QK_GAIN;
                    QuickKnobView::new(lbl, trimmed, pct, amber)
                } else {
                    QuickKnobView::new(trimmed_short, b"--", 0, flash)
                }
            }
            QuickKnobTarget::Absent => QuickKnobView::new(trimmed_short, b"--", 0, flash),
        };
    }
    out
}

/// Builds the default 3 global quick-knob views for FSSD (`P-VOL`, `BPM`, `Gain`/`Drive`/`In dB`).
pub fn build_fssd_quick_knobs(
    output_vol: u8,
    bpm: u16,
    input_level_db: i8,
    effect_ids: &[u32; 12],
    slot_params: &[[f32; crate::MAX_SLOT_PARAMS]; 12],
    active_knob_flash: u8,
) -> [QuickKnobView; 3] {
    build_custom_quick_knobs(
        crate::DEFAULT_FSSD_QUICK_KNOBS,
        output_vol,
        bpm,
        input_level_db,
        effect_ids,
        slot_params,
        0,
        active_knob_flash,
    )
}

fn is_gain_or_drive_name(name: &[u8]) -> bool {
    name.eq_ignore_ascii_case(b"Gain")
        || name.eq_ignore_ascii_case(b"Drive")
        || name.eq_ignore_ascii_case(b"OD")
        || name.eq_ignore_ascii_case(b"Dist")
}

/// Crisp native-pixel 1 px stroke geometric icons for the 2x3 Global Settings tile grid
/// (centered around `(cx, cy)` inside each `96x84` tile; zero stretched/blocky pixels).
#[allow(unused_unsafe)]
fn draw_global_category_icon<S: LcdSink>(sink: &mut S, cat: usize, cx: i32, cy: i32, fg: u16, bg: u16) {
    let px = |s: &mut S, x: i32, y: i32, w: u16, h: u16, col: u16| {
        if x >= 0 && y >= 0 && (x as u16) < LCD_WIDTH && (y as u16) < LCD_HEIGHT {
            unsafe { lcd_draw_rect(s, x as u16, y as u16, w, h, col) };
        }
    };
    match cat {
        0 => {
            // AUDIO: studio speaker cabinet + cone + 2 crisp concentric arc waves
            px(sink, cx - 10, cy - 4, 5, 8, fg);
            px(sink, cx - 9, cy - 3, 3, 6, bg);
            // Flared cone (diagonal 1px steps)
            for d in 0..=5i32 {
                px(sink, cx - 5 + d, cy - 4 - d, 1, 1, fg);
                px(sink, cx - 5 + d, cy + 3 + d, 1, 1, fg);
            }
            px(sink, cx, cy - 9, 1, 18, fg);
            // Inner wave arc
            px(sink, cx + 4, cy - 5, 1, 1, fg);
            px(sink, cx + 5, cy - 4, 1, 8, fg);
            px(sink, cx + 4, cy + 4, 1, 1, fg);
            // Outer wave arc
            px(sink, cx + 7, cy - 8, 1, 1, fg);
            px(sink, cx + 8, cy - 7, 1, 2, fg);
            px(sink, cx + 9, cy - 5, 1, 10, fg);
            px(sink, cx + 8, cy + 5, 1, 2, fg);
            px(sink, cx + 7, cy + 7, 1, 1, fg);
        }
        1 => {
            // CALIB: precision oscilloscope reticle / gain dial
            draw_circle_ring(sink, cx, cy, 9, fg);
            draw_circle_ring(sink, cx, cy, 4, fg);
            px(sink, cx - 1, cy - 1, 2, 2, fg);
            // Cardinal ticks
            px(sink, cx, cy - 12, 1, 4, fg);
            px(sink, cx, cy + 9, 1, 4, fg);
            px(sink, cx - 12, cy, 4, 1, fg);
            px(sink, cx + 9, cy, 4, 1, fg);
        }
        2 => {
            // MIDI/EXP: 5-pin DIN socket + bottom alignment notch
            draw_circle_ring(sink, cx, cy, 10, fg);
            px(sink, cx - 1, cy - 6, 2, 2, fg); // top center pin
            px(sink, cx - 5, cy - 4, 2, 2, fg); // upper left
            px(sink, cx + 4, cy - 4, 2, 2, fg); // upper right
            px(sink, cx - 6, cy + 1, 2, 2, fg); // lower left
            px(sink, cx + 5, cy + 1, 2, 2, fg); // lower right
            px(sink, cx - 2, cy + 7, 4, 2, fg); // bottom notch
        }
        3 => {
            // ENGINE: precision IC chip with inner die & 3 pins per side
            draw_box_outline(sink, (cx - 7) as u16, (cy - 7) as u16, 15, 15, 1, fg);
            draw_box_outline(sink, (cx - 3) as u16, (cy - 3) as u16, 7, 7, 1, fg);
            px(sink, cx - 1, cy - 1, 3, 3, fg);
            for &off in &[-4i32, 0, 4] {
                px(sink, cx + off, cy - 11, 1, 4, fg); // top
                px(sink, cx + off, cy + 8, 1, 4, fg);  // bottom
                px(sink, cx - 11, cy + off, 4, 1, fg); // left
                px(sink, cx + 8, cy + off, 4, 1, fg);  // right
            }
        }
        4 => {
            // LOOPER: sleek circular loop with top-right & bottom-left arrowheads
            draw_circle_ring(sink, cx, cy, 9, fg);
            // Gaps
            px(sink, cx + 6, cy - 4, 5, 4, bg);
            px(sink, cx - 10, cy + 1, 5, 4, bg);
            // Upper-right arrowhead
            px(sink, cx + 5, cy - 9, 4, 1, fg);
            px(sink, cx + 8, cy - 8, 1, 4, fg);
            px(sink, cx + 6, cy - 6, 2, 2, fg);
            // Lower-left arrowhead
            px(sink, cx - 8, cy + 9, 4, 1, fg);
            px(sink, cx - 8, cy + 5, 1, 4, fg);
            px(sink, cx - 7, cy + 5, 2, 2, fg);
            // Center play dot
            px(sink, cx - 1, cy - 1, 3, 3, fg);
        }
        _ => {
            // SYSTEM: 3 sleek horizontal precision fader sliders
            for &(dy, knob_dx) in &[(-6i32, -3i32), (0i32, 4i32), (6i32, -1i32)] {
                px(sink, cx - 10, cy + dy, 21, 1, fg);
                px(sink, cx + knob_dx - 2, cy + dy - 2, 5, 5, bg);
                draw_box_outline(sink, (cx + knob_dx - 2) as u16, (cy + dy - 2) as u16, 5, 5, 1, fg);
            }
        }
    }
}

/// Slim 4 px top-edge split level meter (`y = 0..4`):
/// left half = Input (ADC), right half = Output (Post-DSP), with peak-hold dots.
#[allow(unused_unsafe)]
fn draw_top_edge_meter<S: LcdSink>(
    sink: &mut S,
    in_lvl: u8,
    in_peak: u8,
    in_clip: bool,
    out_lvl: u8,
    out_peak: u8,
    out_clip: bool,
) {
    const TROUGH: u16 = rgb565(8, 10, 13);   // #080A0D
    const M_GREEN: u16 = rgb565(34, 197, 94); // #22C55E
    const M_AMBER: u16 = rgb565(245, 158, 11); // #F59E0B
    const M_RED: u16 = rgb565(239, 68, 68);   // #EF4444
    const M_PEAK: u16 = rgb565(255, 255, 255);
    const M_DIV: u16 = rgb565(42, 45, 52);

    unsafe {
        lcd_draw_rect(sink, 0, TOP_METER_Y, LCD_WIDTH, TOP_METER_H, TROUGH);
        lcd_draw_rect(sink, 159, TOP_METER_Y, 2, TOP_METER_H, M_DIV);

        let draw_half = |s: &mut S, x0: u16, w: u16, lvl: u8, peak: u8, clip: bool| {
            let l = lvl.min(100) as u16;
            let fill = (l * w + 50) / 100;
            let g_end = (65 * w) / 100;
            let a_end = (88 * w) / 100;
            if fill > 0 {
                let gw = fill.min(g_end);
                if gw > 0 {
                    lcd_draw_rect(s, x0, TOP_METER_Y, gw, TOP_METER_H, M_GREEN);
                }
                if fill > g_end {
                    let aw = fill.min(a_end).saturating_sub(g_end);
                    if aw > 0 {
                        lcd_draw_rect(s, x0 + g_end, TOP_METER_Y, aw, TOP_METER_H, M_AMBER);
                    }
                }
                if fill > a_end {
                    let rw = fill.saturating_sub(a_end);
                    if rw > 0 {
                        lcd_draw_rect(s, x0 + a_end, TOP_METER_Y, rw, TOP_METER_H, M_RED);
                    }
                }
            }
            if clip {
                lcd_draw_rect(s, x0 + w.saturating_sub(4), TOP_METER_Y, 4, TOP_METER_H, M_RED);
            }
            let pk = peak.min(100) as u16;
            if pk > 2 {
                let px_off = ((pk * w) / 100).min(w.saturating_sub(2));
                lcd_draw_rect(s, x0 + px_off, TOP_METER_Y, 2, TOP_METER_H, if clip { M_RED } else { M_PEAK });
            }
        };

        // Left half: Input (ADC), x=2..156 (155 px)
        draw_half(sink, 2, 155, in_lvl, in_peak, in_clip);
        // Right half: Output (Post-DSP), x=163..317 (155 px)
        draw_half(sink, 163, 155, out_lvl, out_peak, out_clip);
    }
}

/// Unified high-visibility 3-column bar-block quick knob dock (`y = 177..239`).
#[allow(unused_unsafe)]
fn draw_quick_knob_dock<S: LcdSink>(
    sink: &mut S,
    knobs: &[QuickKnobView; 3],
    prev_knobs: Option<&[QuickKnobView; 3]>,
    full_redraw: bool,
) {
    const DOCK_BG: u16 = UI_MATTE_TOP;
    const DOCK_DIV: u16 = UI_MATTE_HAIRLINE;
    const DOCK_TROUGH: u16 = UI_MATTE_TRACK;
    const DOCK_ACCENT: u16 = UI_MATTE_ACCENT;
    const DOCK_LABEL: u16 = UI_MATTE_TEXT_SEC;
    const DOCK_VAL: u16 = UI_MATTE_TEXT_PRI;
    const DOCK_BORDER: u16 = UI_MATTE_HAIRLINE;

    unsafe {
        if full_redraw {
            lcd_draw_rect(sink, 0, QUICK_DOCK_Y - 1, LCD_WIDTH, 1, DOCK_BORDER);
            lcd_draw_rect(sink, 0, QUICK_DOCK_Y, LCD_WIDTH, QUICK_DOCK_H, DOCK_BG);
            lcd_draw_rect(sink, 106, QUICK_DOCK_Y + 8, 1, QUICK_DOCK_H - 16, DOCK_DIV);
            lcd_draw_rect(sink, 213, QUICK_DOCK_Y + 8, 1, QUICK_DOCK_H - 16, DOCK_DIV);
        }

        const COL_X: [u16; 3] = [0, 107, 214];
        const COL_W: [u16; 3] = [106, 106, 106];

        for i in 0..3 {
            let k = &knobs[i];
            if !full_redraw && prev_knobs.is_some_and(|pk| &pk[i] == k) {
                continue;
            }
            let cx = COL_X[i];
            let cw = COL_W[i];
            if !full_redraw {
                lcd_draw_rect(sink, cx, QUICK_DOCK_Y, cw, QUICK_DOCK_H, DOCK_BG);
            }
            let ll = (k.label_len as usize).min(12);
            if ll > 0 {
                let lw = (ll as u16) * 6;
                let lx = cx + (cw.saturating_sub(lw)) / 2;
                lcd_draw_bytes(sink, lx, QUICK_DOCK_Y + 8, &k.label[..ll], DOCK_LABEL, DOCK_BG, 1);
            }
            // Clean 6 px filled horizontal bar inside matte track trough (single deliberate accent)
            let bar_w = 82u16;
            let bar_h = 6u16;
            let bx = cx + (cw - bar_w) / 2;
            let by = QUICK_DOCK_Y + 23;
            lcd_draw_rect(sink, bx, by, bar_w, bar_h, DOCK_TROUGH);
            let fill_w = (((k.pct.min(100) as u32) * (bar_w as u32) + 50) / 100) as u16;
            if fill_w > 0 {
                lcd_draw_rect(sink, bx, by, fill_w.min(bar_w), bar_h, DOCK_ACCENT);
            }
            // Bottom bold centered pure-white tabular value (2x up to 7 chars, 1x fallback for >=8 chars)
            let vl = (k.value_len as usize).min(10);
            if vl > 0 {
                let scale: u8 = if vl <= 7 { 2 } else { 1 };
                let vw = (vl as u16) * 6 * (scale as u16);
                let vx = cx + (cw.saturating_sub(vw)) / 2;
                let vy = if scale == 2 { QUICK_DOCK_Y + 37 } else { QUICK_DOCK_Y + 41 };
                lcd_draw_bytes(sink, vx, vy, &k.value[..vl], DOCK_VAL, DOCK_BG, scale);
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
    pub tuner_a4_hz: u16,
    pub tuner_input_src: u8,
    pub tuner_offset_cents: i8,
    pub tuner_flat_semitones: u8,
    pub tuner_page: u8,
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
    pub input_meter_level: u8,
    pub input_meter_peak: u8,
    pub input_meter_clip: bool,
    pub output_meter_peak: u8,
    pub fssd_knobs: [QuickKnobView; 3],
    pub active_knob_flash: u8,
    pub custom_lcd: &'a crate::CustomLcdLayout,
    pub custom_eids: Option<&'a [u32; 12]>,
    pub custom_params: Option<&'a [[f32; crate::MAX_SLOT_PARAMS]; 12]>,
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
    tuner_a4_hz: u16,
    tuner_input_src: u8,
    tuner_offset_cents: i8,
    tuner_flat_semitones: u8,
    tuner_page: u8,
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
    #[allow(dead_code)]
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
    input_meter_level: u8,
    input_meter_peak: u8,
    input_meter_clip: bool,
    output_meter_peak: u8,
    fssd_knobs: [QuickKnobView; 3],
    #[allow(dead_code)]
    active_knob_flash: u8,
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
    #[allow(dead_code)]
    exp1_b_active: bool,
    auto_trim_rem_ms: u16,
    auto_trim_peak: f32,
    auto_trim_live_peak: f32,
    auto_trim_rec_db: i8,
    factory_reset_arm: bool,
    custom_lcd_hash: u32,
}

fn stomp_cfg_digest(cfg: &crate::midi::PresetMidiConfig) -> u16 {
    let mut raw = [0u8; crate::midi::PresetMidiConfig::WIRE_LEN];
    cfg.encode(&mut raw);
    crate::crc16_modbus(&raw)
}

/// Persistent frame diff cache (placed in `.sdram_bss` on firmware, heap/stack on emulator).
pub struct UiRenderCache {
    prev: Option<CachedUiState>,
    custom_widget_hashes: [u32; crate::CUSTOM_LCD_MAX_WIDGETS],
    custom_widget_valid: u16,
}

impl Default for UiRenderCache {
    fn default() -> Self {
        Self::new()
    }
}

impl UiRenderCache {
    pub const fn new() -> Self {
        Self {
            prev: None,
            custom_widget_hashes: [0; crate::CUSTOM_LCD_MAX_WIDGETS],
            custom_widget_valid: 0,
        }
    }
    pub fn invalidate(&mut self) {
        self.prev = None;
        self.custom_widget_valid = 0;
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
        32 => a.startup_view == b.startup_view,
        33 => true,
        34 => a.fs_ab_hold_mode == b.fs_ab_hold_mode,
        35..=39 => a.enabled_fs_modes == b.enabled_fs_modes,
        40 => a.hybrid_layout == b.hybrid_layout,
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
        3 => a.exp1_b_target == b.exp1_b_target,
        4 => a.exp_cal_min == b.exp_cal_min,
        5 => a.exp_cal_max == b.exp_cal_max,
        7 => a.exp2_target == b.exp2_target,
        8 => a.exp2_cal_min == b.exp2_cal_min,
        9 => a.exp2_cal_max == b.exp2_cal_max,
        11 => a.exp_curve == b.exp_curve,
        12 => a.exp_invert == b.exp_invert,
        13 => a.exp_auto_engage == b.exp_auto_engage,
        14 => a.exp2_auto_engage == b.exp2_auto_engage,
        15 => a.exp1_toe_thresh == b.exp1_toe_thresh,
        16 => a.exp1_toe_cal_raw == b.exp1_toe_cal_raw,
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
        tuner_a4_hz: state.tuner_a4_hz,
        tuner_input_src: state.tuner_input_src,
        tuner_offset_cents: state.tuner_offset_cents,
        tuner_flat_semitones: state.tuner_flat_semitones,
        tuner_page: state.tuner_page,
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
        input_meter_level: state.input_meter_level.min(100),
        input_meter_peak: state.input_meter_peak.min(100),
        input_meter_clip: state.input_meter_clip,
        output_meter_peak: state.output_meter_peak.min(100),
        fssd_knobs: state.fssd_knobs,
        active_knob_flash: state.active_knob_flash,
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
        custom_lcd_hash: state.custom_lcd.content_hash(),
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
        let tuner_toggled = prev_opt
            .map(|p| p.tuner_enabled != state.tuner_enabled)
            .unwrap_or(false);
        let custom_active = !state.tuner_enabled
            && (state.page == UiPage::CustomMain
                || (state.global.startup_view == crate::STARTUP_VIEW_CUSTOM
                    && matches!(state.page, UiPage::BlockParams | UiPage::StompGig)
                    && state.custom_lcd.screen_enabled()));
        let is_fullscreen_page = state.tuner_enabled
            || custom_active
            || matches!(state.page, UiPage::StompGig | UiPage::CustomMain);
        let simplified_home = !state.tuner_enabled
            && !custom_active
            && state.page == UiPage::Home
            && state.global.startup_view == crate::STARTUP_VIEW_SIMPLIFIED
            && state.global.footswitch_mode != 1;
        let simplified_stomp_inline = !state.tuner_enabled
            && !custom_active
            && state.page == UiPage::Home
            && state.global.startup_view == crate::STARTUP_VIEW_SIMPLIFIED
            && state.global.footswitch_mode == 1;
        let simplified_home_changed = prev_opt
            .map(|p| {
                (!p.tuner_enabled
                    && p.page == UiPage::Home
                    && p.global.startup_view == crate::STARTUP_VIEW_SIMPLIFIED
                    && p.global.footswitch_mode != 1)
                    != simplified_home
                    || (!p.tuner_enabled
                        && p.page == UiPage::Home
                        && p.global.startup_view == crate::STARTUP_VIEW_SIMPLIFIED
                        && p.global.footswitch_mode == 1)
                        != simplified_stomp_inline
            })
            .unwrap_or(false);
        let custom_layout_changed = prev_opt
            .map(|p| custom_active && p.custom_lcd_hash != cur_snap.custom_lcd_hash)
            .unwrap_or(false);
        let redraw_all = full_clear
            || prev_opt.is_none()
            || page_changed
            || tuner_toggled
            || global_subpage_changed
            || cal_mode_changed
            || ota_mode_changed
            || toast_dismissed
            || simplified_home_changed
            || custom_layout_changed
            || prev_opt.map(|p| p.bootloader_mode != state.bootloader_mode).unwrap_or(false);

        let prev = prev_opt.unwrap_or(cur_snap);

        if redraw_all && !is_fullscreen_page && !simplified_home && !simplified_stomp_inline {
            if full_clear
                || prev_opt.is_none()
                || page_changed
                || global_subpage_changed
                || ota_mode_changed
                || simplified_home_changed
                || prev.bootloader_mode != state.bootloader_mode
            {
                lcd_draw_rect(sink, 0, 0, LCD_WIDTH, LCD_HEIGHT, BG);
                lcd_draw_rect(sink, 0, 0, LCD_WIDTH, 26, TOP_BG);
                lcd_draw_rect(sink, 0, 26, LCD_WIDTH, 1, BORDER);
            } else if cal_mode_changed {
                lcd_draw_rect(sink, 0, 62, LCD_WIDTH, LCD_HEIGHT - 62, BG);
            }
        }

        if !state.tuner_enabled && !custom_active && (state.page == UiPage::StompGig || simplified_home) {
            if redraw_all {
                lcd_draw_rect(sink, 0, 0, LCD_WIDTH, LCD_HEIGHT, BG);
                if simplified_home {
                    lcd_draw_rect(sink, 0, 4, LCD_WIDTH, 22, TOP_BG);
                    lcd_draw_rect(sink, 0, 26, LCD_WIDTH, 1, BORDER);
                }
            }
            if redraw_all
                || state.input_meter_level != prev.input_meter_level
                || state.input_meter_peak != prev.input_meter_peak
                || state.input_meter_clip != prev.input_meter_clip
                || state.meter_level != prev.meter_level
                || state.output_meter_peak != prev.output_meter_peak
                || state.meter_clip != prev.meter_clip
            {
                draw_top_edge_meter(
                    sink,
                    state.input_meter_level,
                    state.input_meter_peak,
                    state.input_meter_clip,
                    state.meter_level,
                    state.output_meter_peak,
                    state.meter_clip,
                );
            }
        }

        let hdr_y: u16 = if simplified_home { 8 } else { 6 };
        let hdr_y_sm: u16 = if simplified_home { 11 } else { 9 };

        // Top bar - non-overlapping HX/QC layout (skipped on full-screen Stomp Deck & CustomMain):
        // Left (6..180): P001 + Preset Name on Home, or page title on subpages.
        // Right (184..314): BT | USB | CPU mini bar | Battery icon + %
        if !is_fullscreen_page && !simplified_home && (redraw_all
            || state.save_banner != prev.save_banner
            || state.cpu_guard_banner != prev.cpu_guard_banner
            || state.preset_dirty != prev.preset_dirty
            || page_changed
            || global_subpage_changed
            || (state.page == UiPage::Home && (state.slot != prev.slot || preset_name != prev.preset_name)))
        {
            lcd_draw_rect(sink, 4, hdr_y.saturating_sub(2), 178, 18, TOP_BG);
            if state.save_banner {
                lcd_draw_bytes(sink, 6, hdr_y, b"SAVED FLASH!", GREEN, TOP_BG, 2);
            } else if state.cpu_guard_banner {
                lcd_draw_bytes(sink, 6, hdr_y, b"EXT->TRB GRD", AMBER, TOP_BG, 2);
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
                lcd_draw_bytes(sink, 6, hdr_y, &slot_buf, AMBER, TOP_BG, 2);
                lcd_draw_bytes(sink, 68, hdr_y, &preset_name[..9], WHITE, TOP_BG, 2);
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
                    UiPage::CustomMain => b"CUSTOM VIEW ",
                    UiPage::QuickKnobMenu => b"QUICK KNOBS ",
                };
                lcd_draw_bytes(sink, 6, hdr_y, title, CYAN, TOP_BG, 2);
            }
        }

        if !is_fullscreen_page && !simplified_home && (redraw_all || state.bt_active != prev.bt_active) {
            let (bt_txt, bt_col) = if state.bt_active {
                (b"BT", BLUE)
            } else {
                (b"BT", EMPTY_COL)
            };
            lcd_draw_bytes(sink, 185, hdr_y_sm, bt_txt, bt_col, TOP_BG, 1);
        }
        if !is_fullscreen_page && !simplified_home && (redraw_all || state.usb_configured != prev.usb_configured) {
            let usb_fg = if state.usb_configured { GREEN } else { MUTED };
            lcd_draw_bytes(sink, 202, hdr_y_sm, b"USB", usb_fg, TOP_BG, 1);
        }
        // Compact CPU mini bar
        let cpu_bar_y = hdr_y_sm.saturating_sub(1);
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
        if !is_fullscreen_page && !simplified_home && (redraw_all
            || fill_w != prev_fill_w
            || bar_col != prev_bar_col
            || state.dsp_warn != prev.dsp_warn)
        {
            let border_col = if state.dsp_warn >= 2 { RED } else { BORDER };
            draw_box_outline(sink, 226, cpu_bar_y, 28, 9, 1, border_col);
            draw_h_bar(sink, 228, cpu_bar_y + 2, 24, 5, fill_w, bar_col, BG);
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
        if !is_fullscreen_page && !simplified_home && (redraw_all
            || state.battery_pct != prev.battery_pct
            || state.battery_charging != prev.battery_charging)
        {
            if redraw_all || bat_col != prev_bat_col {
                draw_box_outline(sink, 260, cpu_bar_y, 13, 9, 1, bat_col);
                lcd_draw_rect(sink, 273, cpu_bar_y + 2, 2, 5, bat_col);
            }
            let fill_w = if pct_valid {
                (((pct as u16) * 9 + 50) / 100).clamp(1, 9)
            } else {
                0
            };
            draw_h_bar(sink, 262, cpu_bar_y + 2, 9, 5, fill_w, bat_col, TOP_BG);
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
            lcd_draw_bytes(sink, 278, hdr_y_sm, &text, bat_col, TOP_BG, 1);
        }

        if state.bootloader_mode {
            if redraw_all {
                lcd_draw_rect(sink, 0, 27, LCD_WIDTH, LCD_HEIGHT - 27, BG);
                lcd_draw_rect(sink, 8, 56, 304, 144, CARD_BG);
                draw_box_outline(sink, 8, 56, 304, 144, 2, AMBER);
                lcd_draw_bytes(sink, 58, 76, b"ENTERING DFU MODE", AMBER, CARD_BG, 2);
                lcd_draw_rect(sink, 52, 108, 216, 26, rgb565(12, 32, 20));
                draw_box_outline(sink, 52, 108, 216, 26, 1, GREEN);
                lcd_draw_bytes(sink, 68, 117, b"AUDIO MUTED - SAFE TO FLASH", GREEN, rgb565(12, 32, 20), 1);
                lcd_draw_bytes(sink, 64, 150, b"Stopping audio & switching", WHITE, CARD_BG, 1);
                lcd_draw_bytes(sink, 82, 168, b"to USB Bootloader...", MUTED, CARD_BG, 1);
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
            let tx = 160u16.saturating_sub(measure_aa_text_width(toast, 2) / 2);
            lcd_draw_bytes(sink, tx, 112, toast, AMBER, rgb565(18, 22, 28), 2);
        }

        cache.prev = Some(cur_snap);
            return;
        }

        if state.tuner_enabled {
            render_fullscreen_tuner(sink, state, &prev, redraw_all);
            if let Some(toast) = state.mode_toast {
                lcd_draw_rect(sink, 72, 102, 176, 36, rgb565(18, 22, 28));
                draw_box_outline(sink, 72, 102, 176, 36, 2, AMBER);
                let tx = 160u16.saturating_sub((toast.len() as u16 * 12) / 2);
                lcd_draw_bytes(sink, tx, 113, toast, AMBER, rgb565(18, 22, 28), 2);
            }
            cache.prev = Some(cur_snap);
            return;
        }

        if custom_active {
            let custom_page_changed = prev_opt
                .map(|p| {
                    state.page == UiPage::BlockParams
                        && (p.param_cursor / 3) != (state.param_cursor / 3)
                })
                .unwrap_or(false);
            let toast_changed = prev_opt
                .map(|p| p.mode_toast_hash != cur_snap.mode_toast_hash)
                .unwrap_or(false);
            let custom_full = redraw_all || custom_page_changed;
            if custom_full || toast_changed {
                cache.custom_widget_valid = 0;
            }
            render_custom_lcd_page_cached(
                sink,
                Some((&mut cache.custom_widget_hashes, &mut cache.custom_widget_valid)),
                state,
                &preset_name,
                custom_full,
            );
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
            UiPage::Home if simplified_stomp_inline => {
                render_simplified_stomp_inline(sink, state, &prev, &preset_name, redraw_all);
            }
            UiPage::Home if simplified_home => {
                render_simplified_home(sink, state, &prev, &preset_name, redraw_all);
            }
            UiPage::Home => {
                let (chain_y, chain_pitch, tile_h, wire_r0, wire_mid, wire_r1, sub_y) =
                    if simplified_home {
                        (37u16, 58u16, 40u16, 56u16, 85u16, 114u16, 148u16)
                    } else {
                        (HOME_CHAIN_Y, 56u16, 38u16, 51u16, 79u16, 107u16, HOME_SUBTITLE_Y)
                    };
                // Signal chain canvas wires (drawn once + restored cleanly around selection)
                if redraw_all {
                    // IN terminal + row 0 trunk
                    lcd_draw_rect(sink, 4, wire_r0 - 3, 6, 8, CYAN);
                    lcd_draw_rect(sink, 10, wire_r0, 6, 2, WIRE);
                    // Right-turn serpentine wire -> mid line -> left-turn -> row 1 -> OUT terminal
                    lcd_draw_rect(sink, 305, wire_r0, 9, 2, WIRE);
                    lcd_draw_rect(sink, 312, wire_r0, 2, 30, WIRE);
                    lcd_draw_rect(sink, 6, wire_mid, 308, 2, WIRE);
                    lcd_draw_rect(sink, 6, wire_mid, 2, 30, WIRE);
                    lcd_draw_rect(sink, 6, wire_r1, 10, 2, WIRE);
                    lcd_draw_rect(sink, 305, wire_r1, 7, 2, WIRE);
                    lcd_draw_rect(sink, 310, wire_r1 - 3, 6, 8, GREEN);
                }

                // Dual parallel `A/B DUAL` indicator on the mid serpentine wire when Amp Mix is active
                if redraw_all || state.amp_mix_active != prev.amp_mix_active {
                    let mix_y = wire_mid.saturating_sub(5);
                    if state.amp_mix_active {
                        lcd_draw_rect(sink, 120, mix_y, 80, 12, TILE_BG);
                        draw_box_outline(sink, 120, mix_y, 80, 12, 1, AMP_MIX_COL);
                        lcd_draw_bytes(sink, 130, mix_y + 3, b"AMP MIX A/B", AMP_MIX_COL, TILE_BG, 1);
                    } else {
                        lcd_draw_rect(sink, 120, mix_y, 80, 12, BG);
                        lcd_draw_rect(sink, 120, wire_mid, 80, 2, WIRE);
                    }
                }

                // 12 chain icon tiles in 2x6 serpentine order
                let prev_sel = (prev.selected_block as usize).min(11);
                let ic_off = if simplified_home { 1u16 } else { 0u16 };
                for pos in 0..12usize {
                    let col = (pos % 6) as u16;
                    let row = (pos / 6) as u16;
                    let bx = 16 + col * 49;
                    let by = chain_y + row * chain_pitch;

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
                            lcd_draw_rect(sink, bx, by, 44, tile_h, BG);
                            draw_box_outline(sink, bx, by, 44, tile_h, 1, EMPTY_COL);
                            lcd_draw_icon_16x12(sink, bx + 14, by + 10 + ic_off, &BLOCK_ICONS_16X12[CATEGORY_COUNT], EMPTY_COL, BG);
                            lcd_draw_bytes(sink, bx + 13, by + 26 + ic_off, b"---", EMPTY_COL, BG, 1);
                        } else {
                            let base_col = if is_mix { AMP_MIX_COL } else { BLOCK_COLORS[cat] };
                            let col_fg = if on { base_col } else { dim_rgb565(base_col) };
                            let tbg = if on { TILE_BG } else { TILE_BYP_BG };
                            lcd_draw_rect(sink, bx, by, 44, tile_h, tbg);
                            draw_box_outline(sink, bx, by, 44, tile_h, 1, col_fg);
                            lcd_draw_rect(sink, bx + 1, by + 1, 42, 3, col_fg);
                            let icon_idx = if is_mix { 12 } else { cat };
                            lcd_draw_icon_16x12(sink, bx + 14, by + 7 + ic_off, &BLOCK_ICONS_16X12[icon_idx], col_fg, tbg);
                            let tag = if is_mix { b"MIX" } else { BLOCK_NAMES[cat] };
                            lcd_draw_bytes(
                                sink,
                                bx + 13,
                                by + 24 + ic_off,
                                tag,
                                if on { WHITE } else { MUTED },
                                tbg,
                                1,
                            );
                            if route == 1 {
                                lcd_draw_rect(sink, bx + 2, by + tile_h - 4, 18, 2, CYAN);
                            } else if route == 2 {
                                lcd_draw_rect(sink, bx + 24, by + tile_h - 4, 18, 2, AMBER);
                            }
                        }
                    }
                    if redraw_all || tile_changed || is_sel != was_sel {
                        draw_box_outline(
                            sink,
                            bx - 2,
                            by - 2,
                            48,
                            tile_h + 4,
                            2,
                            if is_sel { WHITE } else { BG },
                        );
                        // Keep adjacent 2px signal wire flush against either the tile or white selection frame
                        let l_start = bx.saturating_sub(if col == 0 { 6 } else { 5 });
                        let l_end = if is_sel { bx - 2 } else { bx };
                        if l_end > l_start {
                            lcd_draw_rect(sink, l_start, by + 17 + (ic_off * 2), l_end - l_start, 2, WIRE);
                        }
                        if col == 5 {
                            let r_start = if is_sel { bx + 46 } else { bx + 44 };
                            let r_end = bx + 49;
                            if r_end > r_start {
                                lcd_draw_rect(sink, r_start, by + 17 + (ic_off * 2), r_end - r_start, 2, WIRE);
                            }
                        }
                    }
                }

                // Focused block model subtitle banner (`y = 148..175`)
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
                    lcd_draw_rect(sink, 8, sub_y, 304, HOME_SUBTITLE_H, CARD_BG);
                    draw_box_outline(sink, 8, sub_y, 304, HOME_SUBTITLE_H, 1, BORDER);
                    lcd_draw_rect(sink, 8, sub_y, 4, HOME_SUBTITLE_H, sel_accent);
                    if sel_empty {
                        lcd_draw_bytes(sink, 16, sub_y + 7, b"Empty Slot   ", MUTED, CARD_BG, 2);
                        lcd_draw_bytes(sink, 258, sub_y + 10, b"[EMPTY]", EMPTY_COL, CARD_BG, 1);
                    } else {
                        let lbl_str = crate::decode_cstr(state.selected_model_label).trim();
                        let fallback = crate::model_name(
                            sel_cat,
                            crate::effect_model_from_id(state.selected_effect_id, sel),
                        ).1;
                        let full_name = if !lbl_str.is_empty() { lbl_str } else { fallback };
                        let mut m_buf = [b' '; 13];
                        copy_label(&mut m_buf, full_name.as_bytes());
                        lcd_draw_bytes(sink, 16, sub_y + 7, &m_buf, WHITE, CARD_BG, 2);
                        let mut st = *b"[ON ] L+R";
                        if !sel_on {
                            st[1..4].copy_from_slice(b"BYP");
                        }
                        st[6..9].copy_from_slice(if sel_cat == CAT_USB_FX_LOOP { b"L+R" } else { route_badge_3(sel_route) });
                        lcd_draw_bytes(sink, 248, sub_y + 10, &st, if sel_on { GREEN } else { AMBER }, CARD_BG, 1);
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
                            7 => WHITE,
                            _ => def_scene_colors[si],
                        };
                        let s_bg = if is_act { sc_col } else { TOP_BG };
                        let s_fg = if is_act { BG } else { MUTED };
                        let tag = [b'S', b'1' + (si as u8)];
                        lcd_draw_rect(sink, sx, sub_y + 7, 16, 13, s_bg);
                        lcd_draw_bytes(sink, sx + 2, sub_y + 10, &tag, s_fg, s_bg, 1);
                    }
                }

                // Bottom quick strip (y = 169..240 classic, y = 177..239 clean 3-param bar dock in Simplified Rig View)
                let tuner_toggled = !redraw_all && (state.tuner_enabled != prev.tuner_enabled);
                let panel_fresh = redraw_all || tuner_toggled;
                if panel_fresh && (!simplified_home || state.tuner_enabled) {
                    let bot_y = if simplified_home { QUICK_DOCK_Y } else { HOME_BOTTOM_Y };
                    let bot_h = if simplified_home { QUICK_DOCK_H } else { HOME_BOTTOM_H };
                    lcd_draw_rect(sink, 0, bot_y - 1, LCD_WIDTH, 1, BORDER);
                    lcd_draw_rect(sink, 0, bot_y, LCD_WIDTH, bot_h, TOP_BG);
                }

                if state.tuner_enabled {
                    let has_note = state.tuner_midi_note < 12;
                    let prev_has_note = prev.tuner_midi_note < 12;
                    let in_tune = has_note && state.tuner_cents.abs() <= 5;
                    let was_in_tune = prev_has_note && prev.tuner_cents.abs() <= 5;
                    if panel_fresh || state.tuner_mode != prev.tuner_mode {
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
                } else if simplified_home {
                    // Simplified Rig View: show ONLY the 3 customizable bar-block parameters (no body meter / CLIP / EXP / VOL / footer clutter)
                    draw_quick_knob_dock(
                        sink,
                        &state.fssd_knobs,
                        if panel_fresh { None } else { Some(&prev.fssd_knobs) },
                        panel_fresh,
                    );
                } else {
                    let meter_lvl = state.meter_level.min(100);
                    let prev_meter_lvl = prev.meter_level.min(100);
                    if panel_fresh || meter_lvl != prev_meter_lvl || state.meter_clip != prev.meter_clip {
                        draw_audio_meter_bar(
                            sink,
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
                        || state.fssd_knobs != prev.fssd_knobs
                    {
                        if sel_empty && state.global.home_quick_knobs == crate::DEFAULT_HOME_QUICK_KNOBS {
                            lcd_draw_bytes(sink, 12, 197, b"EMPTY SLOT - Hold EDIT to insert FX             ", MUTED, TOP_BG, 1);
                        } else {
                            let mut p_line = [b' '; 48];
                            for k in 0..3 {
                                let qk = &state.fssd_knobs[k];
                                let base = k * 16;
                                let raw_lbl = &qk.label[..(qk.label_len as usize).min(12)];
                                let lbl_end = raw_lbl
                                    .iter()
                                    .rposition(|&b| b != b' ')
                                    .map(|p| p + 1)
                                    .unwrap_or(0);
                                let lbl = &raw_lbl[..lbl_end];
                                let len = lbl.len().min(6);
                                p_line[base..base + len].copy_from_slice(&lbl[..len]);
                                p_line[base + len] = b':';
                                let raw_val = &qk.value[..(qk.value_len as usize).min(10)];
                                let val_end = raw_val
                                    .iter()
                                    .rposition(|&b| b != b' ')
                                    .map(|p| p + 1)
                                    .unwrap_or(0);
                                let val = &raw_val[..val_end];
                                let slot_start = base + len + 1;
                                let slot_end = base + 15;
                                let avail = slot_end.saturating_sub(slot_start);
                                let copy_len = val.len().min(avail);
                                let dst_start = slot_end - copy_len;
                                p_line[dst_start..slot_end].copy_from_slice(&val[..copy_len]);
                            }
                            lcd_draw_bytes(sink, 12, 197, &p_line, CYAN, TOP_BG, 1);
                        }
                    }

                    if panel_fresh {
                        lcd_draw_bytes(sink, 12, 219, b"PARA:Ed ED:On Hld:Chn", MUTED, TOP_BG, 1);
                        lcd_draw_bytes(
                            sink,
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
                        lcd_draw_bytes(
                            sink,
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
                        lcd_draw_rect(sink, 206, 41, 68, 11, CARD_BG);
                        lcd_draw_bytes(sink, 212, 43, b"[EMPTY]", MUTED, CARD_BG, 1);
                    } else if sel_cat == 4 {
                        lcd_draw_rect(sink, 206, 41, 68, 11, CARD_BG);
                        let ctag = amp_category_tag(crate::effect_model_from_id(state.selected_effect_id, sel));
                        let mut st = *b"CLN [ON] ";
                        st[0..3].copy_from_slice(ctag);
                        let slen = if sel_on {
                            8
                        } else {
                            st[5..8].copy_from_slice(b"BYP");
                            st[8] = b']';
                            9
                        };
                        let badge_col = if !sel_on { AMBER } else { CYAN };
                        lcd_draw_bytes(sink, 208, 43, &st[..slen], badge_col, CARD_BG, 1);
                    } else {
                        lcd_draw_rect(sink, 206, 41, 68, 11, CARD_BG);
                        let route_tag = if sel_cat == CAT_USB_FX_LOOP {
                            b"L+R"
                        } else {
                            route_badge_3(sel_route)
                        };
                        let mut st = *b"[ON] L+R ";
                        let slen = if sel_on {
                            st[5..8].copy_from_slice(route_tag);
                            8
                        } else {
                            st[1..4].copy_from_slice(b"BYP");
                            st[4] = b']';
                            st[5] = b' ';
                            st[6..9].copy_from_slice(route_tag);
                            9
                        };
                        let badge_col = if !sel_on {
                            AMBER
                        } else if sel_cat == CAT_USB_FX_LOOP || sel_route == 0 {
                            CYAN
                        } else if sel_route == 1 {
                            rgb565(88, 178, 255)
                        } else {
                            AMBER
                        };
                        lcd_draw_bytes(sink, 212, 43, &st[..slen], badge_col, CARD_BG, 1);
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
                } else if crate::is_rotary_block_edit(
                    state.global.startup_view,
                    state.selected_effect_id,
                    sel,
                ) {
                    render_block_params_rotary(
                        sink,
                        state,
                        &prev,
                        sel,
                        sel_cat,
                        block_col,
                        descs,
                        cursor,
                        redraw_all || effect_changed || cab_ir_toggled || nam_pwr_toggled,
                    );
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

                            // Crisp native-pixel 1px geometric icon (centered at tx+48, ty+26)
                            draw_global_category_icon(
                                sink,
                                cat,
                                (tx + tw / 2) as i32,
                                (ty + 26) as i32,
                                if is_cur { accent } else { WHITE },
                                bg,
                            );

                            // Centered category label
                            let label = GLOBAL_TILE_LABELS[cat];
                            let lw = measure_aa_text_width(label, 1);
                            let lx = tx + (tw.saturating_sub(lw)) / 2;
                            lcd_draw_bytes(sink, lx, ty + 46, label, WHITE, bg, 1);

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
                            let sum_trim = summary
                                .iter()
                                .position(|&b| b != b' ')
                                .and_then(|s| summary.iter().rposition(|&b| b != b' ').map(|e| &summary[s..=e]))
                                .unwrap_or(&summary[..]);
                            let sw = measure_aa_text_width(sum_trim, 1);
                            let sx = tx + (tw.saturating_sub(sw)) / 2;
                            lcd_draw_bytes(sink, sx, ty + 62, sum_trim, if is_cur { accent } else { MUTED }, bg, 1);
                        }

                        if redraw_all {
                            lcd_draw_rect(sink, 8, 218, 304, 18, TOP_BG);
                            lcd_draw_rect(sink, 8, 218, 304, 1, BORDER);
                            let hint = b"PARA:Select  EDIT:Enter  BACK:Exit";
                            let hw = measure_aa_text_width(hint, 1);
                            let hx = 8 + (304u16.saturating_sub(hw)) / 2;
                            lcd_draw_bytes(sink, hx, 223, hint, MUTED, TOP_BG, 1);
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

                        let mut rows: [(u8, bool); 24] = [(0, false); 24];
                        let (row_len, cur_row) = build_global_subpage_rows(cat, cur_pos, &mut rows);
                        let top_row = compute_global_subpage_top_row(&rows[..row_len], cur_row);
                        let mut prev_rows: [(u8, bool); 24] = [(0, false); 24];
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
                            lcd_draw_rect(sink, 314, 60, 4, 154, BG);
                            let total_h: u16 = rows[..row_len]
                                .iter()
                                .map(|&(_, is_hdr)| global_row_pitch(is_hdr))
                                .sum();
                            if total_h > GLOBAL_LIST_BUDGET_PX {
                                let top_y: u16 = rows[..top_row]
                                    .iter()
                                    .map(|&(_, is_hdr)| global_row_pitch(is_hdr))
                                    .sum();
                                let track_h = GLOBAL_LIST_BUDGET_PX;
                                let max_top = total_h.saturating_sub(track_h).max(1);
                                let thumb_h = ((track_h as u32 * track_h as u32) / total_h.max(1) as u32)
                                    .clamp(16, track_h as u32) as u16;
                                let thumb_y = 60
                                    + ((top_y.min(max_top) as u32 * (track_h - thumb_h) as u32)
                                        / max_top as u32) as u16;
                                lcd_draw_rect(sink, 315, 60, 2, track_h, BORDER);
                                lcd_draw_rect(sink, 315, thumb_y, 2, thumb_h, accent);
                            }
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
                                31 => (
                                    b"Mic Out   ",
                                    match g.trrs_mic_route {
                                        crate::TRRS_MIC_ROUTE_MONITOR_LIVE => *b"LiveMon ",
                                        crate::TRRS_MIC_ROUTE_USB_34 => *b"USB 3-4 ",
                                        _ => *b"PhoneCam",
                                    },
                                ),
                                32 => (
                                    b"Def View  ",
                                    match g.startup_view {
                                        crate::STARTUP_VIEW_SIMPLIFIED => *b"Simplifd",
                                        crate::STARTUP_VIEW_CUSTOM => *b"Custom  ",
                                        _ => *b"Original",
                                    },
                                ),
                                33 => (b"QuickKnob ", *b"OPEN >  "),
                                34 => (
                                    b"A+B Hold  ",
                                    if g.fs_ab_hold_mode == crate::FS_AB_HOLD_CYCLE_MODES {
                                        *b"CycleMd "
                                    } else {
                                        *b"Looper  "
                                    },
                                ),
                                35 => (b"En Preset ", fmt_bool_8((g.enabled_fs_modes & (1 << 0)) != 0)),
                                36 => (b"En Stomp  ", fmt_bool_8((g.enabled_fs_modes & (1 << 1)) != 0)),
                                37 => (b"En Scene  ", fmt_bool_8((g.enabled_fs_modes & (1 << 2)) != 0)),
                                38 => (b"En Hybrid ", fmt_bool_8((g.enabled_fs_modes & (1 << 3)) != 0)),
                                39 => (b"En Setlist", fmt_bool_8((g.enabled_fs_modes & (1 << 4)) != 0)),
                                _ => (
                                    b"Hybrid Lay",
                                    match g.hybrid_layout {
                                        crate::HYBRID_LAYOUT_PRESET_FIRST => *b"PstFirst",
                                        crate::HYBRID_LAYOUT_SCENE_PRESET => *b"Scn+Pst ",
                                        _ => *b"Classic ",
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
                                let v_trim = val_txt
                                    .iter()
                                    .position(|&b| b != b' ')
                                    .and_then(|s| val_txt.iter().rposition(|&b| b != b' ').map(|e| &val_txt[s..=e]))
                                    .unwrap_or(&val_txt[..]);
                                let vw = measure_aa_text_width(v_trim, 2);
                                let vx = 200 + (104u16.saturating_sub(vw)) / 2;
                                lcd_draw_bytes(sink, vx, y + 6, v_trim, val_col, pill_bg, 2);
                            }
                            vis_item_n += 1;
                            y += pitch;
                        }

                        if redraw_all {
                            lcd_draw_rect(sink, 8, 218, 304, 18, TOP_BG);
                            lcd_draw_rect(sink, 8, 218, 304, 1, BORDER);
                            let hint = b"PARA:Sel  Push:Edit  BACK:Grid";
                            let hw = measure_aa_text_width(hint, 1);
                            let hx = 8 + (304u16.saturating_sub(hw)) / 2;
                            lcd_draw_bytes(sink, hx, 223, hint, MUTED, TOP_BG, 1);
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
                    }
                    let step_changed = redraw_all
                        || state.exp_cal_step != prev.exp_cal_step
                        || state.exp_cal_target != prev.exp_cal_target;
                    if step_changed {
                        let (title, instr): (&[u8; 20], &[u8; 36]) = match (cal_tgt, state.exp_cal_step) {
                            (0, 1) => (
                                b"STEP 1/3: EXP1 HEEL ",
                                b"Move BUILT-IN EXP ALL THE WAY DOWN  ",
                            ),
                            (0, 2) => (
                                b"STEP 2/3: EXP1 TOE  ",
                                b"Move EXP1 TO NORMAL 100% TOE        ",
                            ),
                            (0, _) => (
                                b"STEP 3/3: HARD PRESS",
                                b"PRESS TOE FIRMLY FOR 1-A/1-B SWITCH ",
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
                        let footer: &[u8; 36] = if cal_tgt == 0 && state.exp_cal_step == 3 {
                            b"PARA/EDIT/SAVE: Capture  BACK:Skip  "
                        } else {
                            b"PARA/EDIT/SAVE: Capture  BACK:Exit  "
                        };
                        lcd_draw_rect(sink, 16, 204, 288, 14, CARD_BG);
                        lcd_draw_bytes(sink, 18, 206, footer, GREEN, CARD_BG, 1);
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
                    if step_changed
                        || cal_min != prev_min
                        || cal_max != prev_max
                        || (cal_tgt == 0 && state.exp_cal_step == 3 && cal_raw != prev_cal_raw)
                    {
                        lcd_draw_rect(sink, 16, 182, 288, 14, CARD_BG);
                        if cal_tgt == 0 && state.exp_cal_step == 3 {
                            let over = if cal_max >= cal_min {
                                cal_raw.min(4095) as i32 - cal_max as i32
                            } else {
                                cal_max as i32 - cal_raw.min(4095) as i32
                            };
                            let mut cal_line = *b"MAX:0000 OVER:+0000           ";
                            format_u16_pad(cal_max.min(4095), &mut cal_line[4..8], 4);
                            if over >= 0 {
                                cal_line[14] = b'+';
                                format_u16_pad((over as u32).min(4095) as u16, &mut cal_line[15..19], 4);
                            } else {
                                cal_line[14] = b'-';
                                format_u16_pad((over.unsigned_abs()).min(4095) as u16, &mut cal_line[15..19], 4);
                            }
                            if over <= 4 {
                                cal_line[20..30].copy_from_slice(b"PUSH HARD!");
                            } else {
                                cal_line[20..30].copy_from_slice(b"OK PRESS  ");
                            }
                            let col = if over > 4 { GREEN } else { AMBER };
                            lcd_draw_bytes(sink, 18, 184, &cal_line, col, CARD_BG, 1);
                        } else {
                            let mut cal_line = *b"CAL MIN: 0000    MAX: 0000  ";
                            format_u16_pad(cal_min.min(4095), &mut cal_line[9..13], 4);
                            format_u16_pad(cal_max.min(4095), &mut cal_line[22..26], 4);
                            lcd_draw_bytes(sink, 18, 184, &cal_line, WHITE, CARD_BG, 1);
                        }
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
                            7 => *b"Whammer ",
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
                            2 => (b"E1-A Tgt  ", fmt_target(g.exp_target)),
                            3 => (b"E1-B Tgt  ", fmt_target(g.exp1_b_target)),
                            4 => (b"EXP1 Min  ", fmt_i32_8(g.exp_cal_min as i32)),
                            5 => (b"EXP1 Max  ", fmt_i32_8(g.exp_cal_max as i32)),
                            6 => (b"EXP1 Cal  ", *b"CALIB > "),
                            7 => (b"EXP2 Tgt  ", fmt_target(g.exp2_target)),
                            8 => (b"EXP2 Min  ", fmt_i32_8(g.exp2_cal_min as i32)),
                            9 => (b"EXP2 Max  ", fmt_i32_8(g.exp2_cal_max as i32)),
                            10 => (b"EXP2 Cal  ", *b"CALIB > "),
                            11 => (
                                b"EXP Curve ",
                                match g.exp_curve {
                                    1 => *b"Log     ",
                                    2 => *b"Exp     ",
                                    3 => *b"S-Curve ",
                                    _ => *b"Linear  ",
                                },
                            ),
                            12 => (b"EXP Inv   ", fmt_bool_8(g.exp_invert)),
                            13 => (b"E1 AutoEng", fmt_auto_eng_8(g.exp_auto_engage)),
                            14 => (b"E2 AutoEng", fmt_auto_eng_8(g.exp2_auto_engage)),
                            15 => (b"Toe Sens  ", fmt_auto_eng_8(g.exp1_toe_thresh)),
                            _ => {
                                let txt = if g.exp1_toe_cal_raw == 0 {
                                    *b"AUTO >  "
                                } else {
                                    let mut b = *b"0000 >  ";
                                    format_u16_pad(g.exp1_toe_cal_raw.min(4095), &mut b[0..4], 4);
                                    b
                                };
                                (b"Toe Cal   ", txt)
                            }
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
                            let val_col = if idx == 6 || idx == 10 || idx == 16 || (is_cur && (state.param_editing || state.exp_draft_dirty)) {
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
                // Full-Screen High-Contrast Stomp Deck (4px top-edge meter + 18px header + 2x4 tiles + 63px bar dock).
                if redraw_all
                    || state.slot != prev.slot
                    || preset_name != prev.preset_name
                    || state.active_scene != prev.active_scene
                    || state.clock_bpm != prev.clock_bpm
                    || state.battery_pct != prev.battery_pct
                    || state.tap_tempo_active != prev.tap_tempo_active
                    || state.tap_blink_on != prev.tap_blink_on
                    || state.midi_learn_active != prev.midi_learn_active
                {
                    lcd_draw_rect(sink, 0, FSSD_HEADER_Y, LCD_WIDTH, FSSD_HEADER_H, TOP_BG);
                    lcd_draw_rect(sink, 0, FSSD_HEADER_Y + FSSD_HEADER_H, LCD_WIDTH, 1, BORDER);
                    if state.midi_learn_active {
                        lcd_draw_bytes(sink, 68, FSSD_HEADER_Y + 5, b"MIDI LEARN: PRESS ANY SWITCH", AMBER, TOP_BG, 1);
                    } else {
                        let mut pbuf = [b'P', b'0', b'0', b'1'];
                        format_u16_pad(
                            crate::normalize_preset_slot(state.slot),
                            &mut pbuf[1..4],
                            3,
                        );
                        lcd_draw_bytes(sink, 6, FSSD_HEADER_Y + 5, &pbuf, AMBER, TOP_BG, 1);
                        lcd_draw_bytes(sink, 36, FSSD_HEADER_Y + 5, &preset_name[..10], WHITE, TOP_BG, 1);
                        let sc = state.active_scene.min(3);
                        lcd_draw_rect(sink, 108, FSSD_HEADER_Y + 3, 24, 12, AMBER);
                        let sc_lbl = [b'S', b'1' + sc];
                        lcd_draw_bytes(sink, 114, FSSD_HEADER_Y + 5, &sc_lbl, BG, AMBER, 1);
                        if state.tap_tempo_active {
                            let t_bg = if state.tap_blink_on { AMBER } else { rgb565(64, 48, 12) };
                            lcd_draw_rect(sink, 140, FSSD_HEADER_Y + 3, 38, 12, t_bg);
                            lcd_draw_bytes(sink, 147, FSSD_HEADER_Y + 5, b"TAP!", BG, t_bg, 1);
                        }
                        let mut bpm_buf = *b"BPM:---";
                        if state.clock_bpm >= 40 {
                            format_u16_pad(state.clock_bpm.min(999), &mut bpm_buf[4..7], 3);
                        }
                        lcd_draw_bytes(
                            sink,
                            196,
                            FSSD_HEADER_Y + 5,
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
                            FSSD_HEADER_Y + 5,
                            &bat_buf,
                            if state.battery_pct <= 20 { RED } else { GREEN },
                            TOP_BG,
                            1,
                        );
                    }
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
                    let ty = FSSD_TILES_Y + row * 76;
                    let tw = 75u16;
                    let th = 72u16;
                    let t0 = stomp.targets[0];
                    let base_col = match stomp.led_color {
                        1 => RED,
                        2 => GREEN,
                        3 => AMBER,
                        4 => BLUE,
                        5 => AMP_MIX_COL,
                        6 => CYAN,
                        7 => WHITE,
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
                    lcd_draw_rect(sink, tx + 5, ty + 4, 30, 11, badge_bg);
                    lcd_draw_bytes(sink, tx + 8, ty + 6, badge_txt, badge_fg, badge_bg, 1);

                    // Top-right glowing LED dot (9x9)
                    lcd_draw_rect(sink, tx + tw - 15, ty + 5, 9, 9, led_col);
                    if active_visual {
                        lcd_draw_rect(sink, tx + tw - 12, ty + 8, 3, 3, WHITE);
                    }

                    // Crisp 11x11 native 1px FX category/action icon in top center slot (tx+42..53, ty+4..15)
                    let icon_idx: usize = if !en {
                        usize::MAX
                    } else {
                        match t0.kind {
                            1 => (state.block_categories[t0.slot.min(11) as usize] as usize).min(11),
                            2 | 16 => 12, // A/B swap
                            4 => 13,      // TAP tempo
                            5 => 14,      // TUN tuner
                            9 => 15,      // DRM drums
                            10..=12 => 16,// SCN scene
                            13 | 14 | 17 => 17, // Looper
                            15 => 18,     // Multi-FX
                            _ => usize::MAX,
                        }
                    };
                    if icon_idx < STOMP_FX_ICONS.len() {
                        draw_stomp_fx_icon(
                            sink,
                            tx + 42,
                            ty + 4,
                            icon_idx,
                            if active_visual { base_col } else { MUTED },
                        );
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
                        ty + 21,
                        &short3,
                        if active_visual { WHITE } else if en { MUTED } else { EMPTY_COL },
                        tile_bg,
                        2,
                    );
                    lcd_draw_bytes(
                        sink,
                        tx + 8,
                        ty + 40,
                        &sub_lbl,
                        if active_visual { GREEN } else if en { MUTED } else { EMPTY_COL },
                        tile_bg,
                        1,
                    );

                    // Bottom bar: trigger mode + CC badge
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
                    lcd_draw_bytes(sink, tx + 8, ty + 56, &foot, if en { AMBER } else { EMPTY_COL }, tile_bg, 1);
                }

                // Bottom unified 3-column global quick-knob dock (`P-VOL`, `BPM`, `Gain`) OR Tuner overlay
                let tuner_toggled = !redraw_all && (state.tuner_enabled != prev.tuner_enabled);
                let panel_fresh = redraw_all || tuner_toggled;
                if state.tuner_enabled {
                    if panel_fresh {
                        lcd_draw_rect(sink, 0, QUICK_DOCK_Y - 1, LCD_WIDTH, 1, BORDER);
                        lcd_draw_rect(sink, 0, QUICK_DOCK_Y, LCD_WIDTH, QUICK_DOCK_H, TOP_BG);
                    }
                    let has_note = state.tuner_midi_note < 12;
                    let prev_has_note = prev.tuner_midi_note < 12;
                    let in_tune = has_note && state.tuner_cents.abs() <= 5;
                    let was_in_tune = prev_has_note && prev.tuner_cents.abs() <= 5;
                    if panel_fresh || state.tuner_mode != prev.tuner_mode {
                        if state.tuner_mode == 2 {
                            lcd_draw_rect(sink, 14, 179, 56, 12, RED);
                            lcd_draw_bytes(sink, 24, 181, b"MUTED", WHITE, RED, 1);
                        } else {
                            lcd_draw_rect(sink, 14, 179, 56, 12, rgb565(18, 62, 74));
                            lcd_draw_bytes(sink, 20, 181, b"BYPASS", CYAN, rgb565(18, 62, 74), 1);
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
                        lcd_draw_bytes(sink, 16, 196, &note_str, note_col, TOP_BG, 3);
                    }
                    const BAR_X: u16 = 100;
                    const BAR_W: u16 = 196;
                    const CENTER_X: u16 = BAR_X + BAR_W / 2 - 1;
                    let marker_x = tuner_marker_x(if has_note { state.tuner_cents } else { 0 });
                    let prev_mx = tuner_marker_x(if prev_has_note { prev.tuner_cents } else { 0 });
                    let m_col = if !has_note { MUTED } else if in_tune { GREEN } else { AMBER };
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
                        let tick_col = if !has_note { BORDER } else if in_tune { GREEN } else { CYAN };
                        lcd_draw_rect(sink, BAR_X, 186, BAR_W, 4, TOP_BG);
                        lcd_draw_rect(sink, BAR_X, 214, BAR_W, 4, TOP_BG);
                        let mut sx = BAR_X + strobe_shift;
                        while sx + 6 <= BAR_X + BAR_W {
                            lcd_draw_rect(sink, sx, 186, 6, 4, tick_col);
                            lcd_draw_rect(sink, sx, 214, 6, 4, tick_col);
                            sx += 14;
                        }
                    }
                } else {
                    draw_quick_knob_dock(
                        sink,
                        &state.fssd_knobs,
                        if panel_fresh { None } else { Some(&prev.fssd_knobs) },
                        panel_fresh,
                    );
                }

                if let Some(toast) = state.mode_toast {
                    lcd_draw_rect(sink, 72, 102, 176, 36, rgb565(18, 22, 28));
                    draw_box_outline(sink, 72, 102, 176, 36, 2, AMBER);
                    let tx = 160u16.saturating_sub(measure_aa_text_width(toast, 2) / 2);
                    lcd_draw_bytes(sink, tx, 112, toast, AMBER, rgb565(18, 22, 28), 2);
                }
                if state.stomp_help_open && (redraw_all || !prev.stomp_help_open) {
                    lcd_draw_rect(sink, 14, 30, 292, 184, CARD_BG);
                    draw_box_outline(sink, 14, 30, 292, 184, 1, CYAN);
                    lcd_draw_bytes(sink, 24, 38, b"STOMP DECK GUIDE", AMBER, CARD_BG, 2);
                    lcd_draw_bytes(sink, 24, 62,  b"PARA Turn  : Prev / Next Preset", WHITE, CARD_BG, 1);
                    lcd_draw_bytes(sink, 24, 78,  b"PARA/EDIT  : Open Original (2x6 Chain)", CYAN, CARD_BG, 1);
                    lcd_draw_bytes(sink, 24, 94,  b"K1 / K2 / K3 : P-VOL | BPM | Gain", WHITE, CARD_BG, 1);
                    lcd_draw_bytes(sink, 24, 110, b"Hold FS A  : Tap Tempo (2.5s timeout)", MUTED, CARD_BG, 1);
                    lcd_draw_bytes(sink, 24, 126, b"Hold FS B  : Cycle Preset/Stomp/Scene", MUTED, CARD_BG, 1);
                    lcd_draw_bytes(sink, 24, 142, b"A+B Tap    : Tuner [A]Mute/Byp [B]Exit", AMBER, CARD_BG, 1);
                    lcd_draw_bytes(sink, 24, 158, b"A+B Hold   : Cycle All 4 FS Modes", MUTED, CARD_BG, 1);
                    lcd_draw_bytes(sink, 24, 180, b"EDIT / BACK: Close Help", GREEN, CARD_BG, 1);
                }
            }
            UiPage::Looper => {
                use crate::looper::LooperState;
                let lp = state.looper;
                let plp = prev.looper;
                if redraw_all {
                    lcd_draw_rect(sink, 8, 34, 304, 184, CARD_BG);
                    draw_box_outline(sink, 8, 34, 304, 184, 1, BORDER);
                    lcd_draw_bytes(sink, 16, 44, b"HARDWARE LOOPER", CYAN, CARD_BG, 2);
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
                    lcd_draw_bytes(sink, 260, 48, ch_lbl, MUTED, CARD_BG, 1);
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
                    || state.global.input_level_db != prev.global.input_level_db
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
            UiPage::CustomMain => {
                render_custom_lcd_page(sink, state, &preset_name, redraw_all);
            }
            UiPage::QuickKnobMenu => {
                render_quick_knob_menu(sink, state, &prev, redraw_all);
            }
        }

        if let Some(toast) = state.mode_toast {
            lcd_draw_rect(sink, 72, 102, 176, 36, rgb565(18, 22, 28));
            draw_box_outline(sink, 72, 102, 176, 36, 2, AMBER);
            let tx = 160u16.saturating_sub(measure_aa_text_width(toast, 2) / 2);
            lcd_draw_bytes(sink, tx, 112, toast, AMBER, rgb565(18, 22, 28), 2);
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
    lcd_draw_rect(sink, 232, 93, 64, 12, CARD_BG);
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
    lcd_draw_rect(sink, 24, 146, 76, 12, CARD_BG);
    lcd_draw_bytes(sink, 24, 146, &pk_buf, AMBER, CARD_BG, 1);

    // Current vs recommended gain readout
    let mut cur_buf = *b"+00dB";
    format_signed_db(current_trim_db, &mut cur_buf);
    lcd_draw_rect(sink, 80, 166, 68, 16, CARD_BG);
    lcd_draw_bytes(sink, 80, 166, &cur_buf, TEXT, CARD_BG, 2);

    let mut rec_buf = *b"+00dB";
    format_signed_db(recommended_trim_db, &mut rec_buf);
    lcd_draw_rect(sink, 212, 166, 68, 16, CARD_BG);
    lcd_draw_bytes(sink, 212, 166, &rec_buf, GREEN, CARD_BG, 2);
}

/// Native 11x11 1-bit monochrome FX category & stomp action icons stored strictly in `.rodata`
/// (ZERO DTCM / `.ocram_dma` footprint; bit 10 = leftmost pixel, bit 0 = rightmost pixel).
const STOMP_FX_ICONS: [[u16; 11]; 19] = [
    // 0: CMP (compressed waveform envelope)
    [0x000, 0x000, 0x401, 0x401, 0x7FF, 0x202, 0x7FF, 0x401, 0x401, 0x000, 0x000],
    // 1: WAH (swept bandpass peak)
    [0x000, 0x020, 0x050, 0x088, 0x104, 0x202, 0x401, 0x000, 0x7FF, 0x000, 0x000],
    // 2: DST (hard-clipped drive wave)
    [0x000, 0x0F8, 0x104, 0x104, 0x104, 0x104, 0x104, 0x104, 0x603, 0x000, 0x000],
    // 3: NAM (neural diamond network)
    [0x020, 0x050, 0x088, 0x124, 0x252, 0x4F9, 0x252, 0x124, 0x088, 0x050, 0x020],
    // 4: AMP (head/tube contour)
    [0x000, 0x3FE, 0x401, 0x555, 0x401, 0x7FF, 0x489, 0x489, 0x7FF, 0x000, 0x000],
    // 5: NR (noise gate threshold step)
    [0x000, 0x01F, 0x010, 0x010, 0x010, 0x7FF, 0x020, 0x040, 0x780, 0x000, 0x000],
    // 6: CAB (speaker cone cabinet)
    [0x3FE, 0x401, 0x471, 0x489, 0x505, 0x525, 0x505, 0x489, 0x471, 0x401, 0x3FE],
    // 7: EQ (3 vertical slider faders)
    [0x208, 0x208, 0x708, 0x21C, 0x208, 0x228, 0x228, 0x270, 0x228, 0x228, 0x228],
    // 8: MOD (smooth sine LFO)
    [0x000, 0x000, 0x1C0, 0x220, 0x410, 0x411, 0x00A, 0x004, 0x000, 0x000, 0x000],
    // 9: DLY (decaying echo taps)
    [0x400, 0x400, 0x480, 0x480, 0x490, 0x490, 0x492, 0x492, 0x492, 0x7FF, 0x000],
    // 10: RVB (ambient decay shimmer)
    [0x400, 0x400, 0x500, 0x540, 0x550, 0x554, 0x555, 0x555, 0x7FF, 0x000, 0x000],
    // 11: VOL (volume ramp wedge)
    [0x000, 0x001, 0x003, 0x007, 0x00F, 0x01F, 0x03F, 0x07F, 0x0FF, 0x1FF, 0x000],
    // 12: A/B swap arrows
    [0x000, 0x040, 0x060, 0x7FF, 0x060, 0x040, 0x010, 0x030, 0x7FF, 0x030, 0x010],
    // 13: TAP tempo pulse
    [0x020, 0x020, 0x050, 0x050, 0x088, 0x707, 0x088, 0x050, 0x020, 0x020, 0x000],
    // 14: TUN tuning fork
    [0x104, 0x104, 0x104, 0x104, 0x088, 0x070, 0x020, 0x020, 0x020, 0x070, 0x000],
    // 15: DRM drums / rhythm
    [0x000, 0x3FE, 0x401, 0x7FF, 0x491, 0x491, 0x491, 0x491, 0x3FE, 0x000, 0x000],
    // 16: SCN scene layers
    [0x000, 0x020, 0x0D8, 0x306, 0x401, 0x202, 0x505, 0x202, 0x104, 0x088, 0x000],
    // 17: Looper ring arrow
    [0x000, 0x0E0, 0x110, 0x208, 0x208, 0x20F, 0x20C, 0x110, 0x0E0, 0x000, 0x000],
    // 18: Multi-FX 2x2 grid
    [0x000, 0x39E, 0x39E, 0x39E, 0x000, 0x000, 0x39E, 0x39E, 0x39E, 0x000, 0x000],
];

#[inline]
#[allow(unused_unsafe)]
fn draw_stomp_fx_icon<S: LcdSink>(sink: &mut S, x: u16, y: u16, icon_idx: usize, color: u16) {
    let rows = &STOMP_FX_ICONS[icon_idx];
    for (ry, &bits) in rows.iter().enumerate() {
        let mut rx = 0u16;
        while rx < 11 {
            if (bits & (1u16 << (10 - rx))) != 0 {
                let start = rx;
                while rx < 11 && (bits & (1u16 << (10 - rx))) != 0 {
                    rx += 1;
                }
                unsafe {
                    lcd_draw_rect(sink, x + start, y + (ry as u16), rx - start, 1, color);
                }
            } else {
                rx += 1;
            }
        }
    }
}

// Shared matte high-contrast RGB565 palette tokens (flash `.rodata`, zero DTCM).
// Secondary/muted text tokens meet >= 4.5:1 contrast against both `UI_MATTE_BG` and `UI_MATTE_SURFACE`.
const UI_MATTE_BG: u16 = rgb565(11, 13, 16);          // #0B0D10 deep matte obsidian
const UI_MATTE_TOP: u16 = rgb565(17, 19, 23);         // #111317 subtle matte bar
const UI_MATTE_SURFACE: u16 = rgb565(24, 27, 33);     // #181B21 neutral lifted dial/card
const UI_MATTE_SURFACE_HI: u16 = rgb565(31, 35, 42);  // #1F232A active dial center
const UI_MATTE_TRACK: u16 = rgb565(46, 52, 62);       // #2E343E unfilled 270° track
const UI_MATTE_TRACK_DIM: u16 = rgb565(33, 37, 45);   // #21252D inactive dimmed track
const UI_MATTE_RIM: u16 = rgb565(68, 76, 90);         // #444C5A crisp active center rim
const UI_MATTE_RIM_DIM: u16 = rgb565(36, 41, 49);     // #242931 quiet inactive center rim
const UI_MATTE_HAIRLINE: u16 = rgb565(38, 43, 52);    // #262B34 subtle hairline divider
const UI_MATTE_TEXT_PRI: u16 = rgb565(244, 246, 250); // #F4F6FA primary (~18.0:1 on BG)
const UI_MATTE_TEXT_SEC: u16 = rgb565(164, 172, 186); // #A4ACBA secondary (~8.5:1 on BG)
const UI_MATTE_TEXT_DIM: u16 = rgb565(126, 135, 150); // #7E8796 small labels (~5.4:1 on BG)
const UI_MATTE_ACCENT: u16 = rgb565(66, 188, 228);    // #42BCE4 single active accent (~8.8:1)
const UI_MATTE_ACCENT_DIM: u16 = rgb565(88, 114, 128);// #587280 dimmed inactive arc fill
const UI_MATTE_SEM_EDIT: u16 = rgb565(238, 178, 62);  // #EEB23E semantic editing state (~10.3:1)
const UI_MATTE_SEM_OK: u16 = rgb565(67, 209, 88);     // #43D158 semantic active / in-tune
const UI_MATTE_SEM_WARN: u16 = rgb565(229, 57, 53);   // #E53935 semantic clip / critical

/// Exact integer Q8 sine table over `[0°, 90°]` (`sin(i * 90° / 64) * 256`) in `.rodata`.
const SIN_Q8_QUAD: [u16; 65] = [
    0, 6, 13, 19, 25, 31, 38, 44, 50, 56, 62, 68, 74, 80, 86, 92, 98, 104, 109, 115, 121, 126,
    132, 137, 142, 147, 152, 157, 162, 167, 172, 177, 181, 185, 190, 194, 198, 202, 206, 209, 213,
    216, 220, 223, 226, 229, 231, 234, 237, 239, 241, 243, 245, 247, 248, 250, 251, 252, 253, 254,
    255, 255, 256, 256, 256,
];

/// Exact integer Q2 arctan table over `[0, 1]` (`round(atan(i/64) * 180 / pi * 4)`) in `.rodata`.
const ATAN_Q2_OCT: [u8; 65] = [
    0, 4, 7, 11, 14, 18, 21, 25, 29, 32, 36, 39, 42, 46, 49, 53, 56, 60, 63, 66, 69, 73, 76, 79,
    82, 85, 88, 91, 95, 98, 100, 103, 106, 109, 112, 115, 117, 120, 123, 125, 128, 131, 133, 136,
    138, 140, 143, 145, 147, 150, 152, 154, 156, 159, 161, 163, 165, 167, 169, 171, 173, 175, 176,
    178, 180,
];

#[inline]
fn blend_rgb565(bg: u16, fg: u16, alpha: u8) -> u16 {
    if alpha == 0 {
        return bg;
    }
    if alpha == 255 {
        return fg;
    }
    let a = (alpha as u32) + ((alpha as u32) >> 7); // 1..=256 exact
    let inv = 256 - a;
    let r = (((bg >> 11) as u32 * inv + (fg >> 11) as u32 * a) >> 8) & 0x1F;
    let g = ((((bg >> 5) & 0x3F) as u32 * inv + ((fg >> 5) & 0x3F) as u32 * a) >> 8) & 0x3F;
    let b = (((bg & 0x1F) as u32 * inv + (fg & 0x1F) as u32 * a) >> 8) & 0x1F;
    ((r << 11) | (g << 5) | b) as u16
}

#[inline]
fn isqrt_u32(n: u32) -> u32 {
    let mut x = n;
    let mut r = 0u32;
    let mut bit = 1u32 << 30;
    while bit > x {
        bit >>= 2;
    }
    while bit != 0 {
        if x >= r + bit {
            x -= r + bit;
            r = (r >> 1) + bit;
        } else {
            r >>= 1;
        }
        bit >>= 2;
    }
    r
}

/// Returns `(sin, cos)` in Q8 (`-256..=256`) for angle in quarter-degrees (`-720..=720`, 0 = 12:00).
#[inline]
fn sin_cos_q8_deg_q2(deg_q2: i32) -> (i32, i32) {
    let mut a = deg_q2.rem_euclid(1440);
    let q = |x: i32| -> i32 {
        let idx = ((x * 64 + 180) / 360).clamp(0, 64) as usize;
        SIN_Q8_QUAD[idx] as i32
    };
    if a <= 360 {
        (q(a), q(360 - a))
    } else if a <= 720 {
        a -= 360;
        (q(360 - a), -q(a))
    } else if a <= 1080 {
        a -= 720;
        (-q(a), -q(360 - a))
    } else {
        a -= 1080;
        (-q(360 - a), q(a))
    }
}

/// Returns clockwise angle from 12:00 (`dx=0, dy<0`) in quarter-degrees (`-720..=720`).
#[inline]
fn atan2_clock_deg_q2(dx: i32, dy: i32) -> i32 {
    let up = -dy;
    let ax = dx.abs();
    let ay = up.abs();
    let base = if ax == 0 && ay == 0 {
        0
    } else if ay >= ax {
        let idx = ((ax * 64 + ay / 2) / ay).clamp(0, 64) as usize;
        ATAN_Q2_OCT[idx] as i32
    } else {
        let idx = ((ay * 64 + ax / 2) / ax).clamp(0, 64) as usize;
        360 - (ATAN_Q2_OCT[idx] as i32)
    };
    let ang = if up >= 0 { base } else { 720 - base };
    if dx >= 0 { ang } else { -ang }
}

/// Converts a signed distance in Q4 (`1/16 px`, negative = inside) into 0..=255 anti-aliased coverage.
#[inline]
fn sdf_cov(sd_q4: i32) -> u8 {
    (((8 - sd_q4).clamp(0, 16) * 255 + 8) >> 4) as u8
}

/// Draws a smooth anti-aliased filled circle centered at `(cx, cy)` with radius `r_q4` (1/16 px).
#[allow(unused_unsafe)]
fn draw_aa_round_dot<S: LcdSink>(sink: &mut S, cx: i32, cy: i32, r_q4: i32, fg: u16, bg: u16) {
    let rad_px = ((r_q4 + 23) >> 4).max(1);
    for dy in -rad_px..=rad_px {
        let py = cy + dy;
        if !(0..LCD_HEIGHT as i32).contains(&py) {
            continue;
        }
        for dx in -rad_px..=rad_px {
            let px = cx + dx;
            if !(0..LCD_WIDTH as i32).contains(&px) {
                continue;
            }
            let d_q4 = isqrt_u32(((dx * dx + dy * dy) << 8) as u32) as i32;
            let cov = sdf_cov(d_q4 - r_q4);
            if cov > 0 {
                let col = blend_rgb565(bg, fg, cov);
                sink.fill_solid(px as u16, py as u16, px as u16, py as u16, col);
            }
        }
    }
}

/// Draws a smooth anti-aliased rounded horizontal pagination pill centered at `(cx, cy)`.
#[allow(unused_unsafe)]
fn draw_aa_pill<S: LcdSink>(sink: &mut S, cx: i32, cy: i32, half_len_q4: i32, r_q4: i32, fg: u16, bg: u16) {
    let rx_px = ((half_len_q4 + r_q4 + 23) >> 4).max(1);
    let ry_px = ((r_q4 + 23) >> 4).max(1);
    for dy in -ry_px..=ry_px {
        let py = cy + dy;
        if !(0..LCD_HEIGHT as i32).contains(&py) {
            continue;
        }
        let dy_q4 = dy << 4;
        for dx in -rx_px..=rx_px {
            let px = cx + dx;
            if !(0..LCD_WIDTH as i32).contains(&px) {
                continue;
            }
            let ax = ((dx << 4).abs() - half_len_q4).max(0);
            let d_q4 = isqrt_u32((ax * ax + dy_q4 * dy_q4) as u32) as i32;
            let cov = sdf_cov(d_q4 - r_q4);
            if cov > 0 {
                let col = blend_rgb565(bg, fg, cov);
                sink.fill_solid(px as u16, py as u16, px as u16, py as u16, col);
            }
        }
    }
}

/// Renders a row of smooth anti-aliased round page dots (active page is a subtle rounded pill).
fn draw_aa_page_dots<S: LcdSink>(
    sink: &mut S,
    center_x: i32,
    center_y: i32,
    total: usize,
    active: usize,
    active_col: u16,
    inactive_col: u16,
    bg: u16,
) {
    let n = total.clamp(1, 8);
    let act = active.min(n - 1);
    const STEP: i32 = 10;
    let total_w = (n as i32 - 1) * STEP + 6;
    let mut x = center_x - total_w / 2;
    for p in 0..n {
        if p == act {
            draw_aa_pill(sink, x + 3, center_y, 32, 34, active_col, bg);
            x += STEP + 6;
        } else {
            draw_aa_round_dot(sink, x, center_y, 31, inactive_col, bg);
            x += STEP;
        }
    }
}

/// Formats a parameter label in clean sentence case while preserving short technical acronyms
/// (`IR`, `EQ`, `NR`, `FX`, `LP`, `HP`, `LR`, `DB`, `HZ`, `MS`).
fn format_knob_label(raw: &[u8], out: &mut [u8; 12]) -> usize {
    let len = raw.len().min(12);
    let mut word_start = 0usize;
    for i in 0..=len {
        let is_end = i == len || raw[i] == b' ' || raw[i] == b'-' || raw[i] == b'/';
        if is_end && i > word_start {
            let wlen = i - word_start;
            let all_caps_acronym = wlen <= 2
                || matches!(
                    &raw[word_start..i],
                    b"BPM" | b"VOL" | b"DRY" | b"WET" | b"MIX" | b"LOW" | b"MID" | b"PAN" | b"EXP"
                        | b"USB" | b"AMP" | b"CAB" | b"NAM" | b"DLY" | b"RVB" | b"MOD" | b"DST"
                        | b"WAH" | b"PRE"
                );
            let is_first = word_start == 0;
            for j in word_start..i {
                let c = raw[j];
                out[j] = if all_caps_acronym {
                    c
                } else if j == word_start && is_first {
                    c.to_ascii_uppercase()
                } else {
                    c.to_ascii_lowercase()
                };
            }
            if i < len {
                out[i] = raw[i];
            }
            word_start = i + 1;
        }
    }
    len
}

/// Renders one smooth anti-aliased matte 270° (`7:30` to `4:30`) circular rotary dial inside a
/// tight `53 × 53` bounding box using pure integer SDF math (zero floats, zero DTCM, zero boxes).
/// `pct_q10` is `0..=1000` (smooth continuous fill or evenly stepped discrete selector index).
#[inline(never)]
#[allow(clippy::too_many_arguments)]
#[allow(unused_unsafe)]
fn draw_rotary_dial_sdf<S: LcdSink>(
    sink: &mut S,
    cx: i32,
    cy: i32,
    pct_q10: u16,
    accent: u16,
    active: bool,
    bg: u16,
) {
    const R_ARC_Q4: i32 = 336;    // 21.0 px
    const HALF_T_Q4: i32 = 38;    // 2.375 px (~4.75 px plush stroke)
    const R_DISC_Q4: i32 = 224;   // 14.0 px matte center disc (clean gap to arc)
    const R_RIM_IN_Q4: i32 = 208; // 13.0 px (1.0 px machined AA rim)
    const R_DOT_Q4: i32 = 144;    // 9.0 px minimal radial indicator dot orbit
    const DOT_R_Q4: i32 = 28;     // 1.75 px dot radius
    const P0_X: i32 = -238;       // -21 * sqrt(0.5) in Q4 (7:30 start cap)
    const P0_Y: i32 = 238;
    const P1_X: i32 = 238;        // +21 * sqrt(0.5) in Q4 (4:30 end cap)
    const P1_Y: i32 = 238;
    const BOX_R: i32 = 26;

    let pq = pct_q10.min(1000) as i32;
    let theta_end_q2 = -540 + (pq * 1080 + 500) / 1000; // -135° .. +135° in quarter-degrees
    let (sn, cs) = sin_cos_q8_deg_q2(theta_end_q2);
    let pv_x = (sn * R_ARC_Q4) >> 8;
    let pv_y = (-cs * R_ARC_Q4) >> 8;
    let dot_x = (sn * R_DOT_Q4) >> 8;
    let dot_y = (-cs * R_DOT_Q4) >> 8;

    let disc_col = if active { UI_MATTE_SURFACE_HI } else { UI_MATTE_SURFACE };
    let rim_col = if active { UI_MATTE_RIM } else { UI_MATTE_RIM_DIM };
    let track_col = if active { UI_MATTE_TRACK } else { UI_MATTE_TRACK_DIM };
    let arc_col = if active { accent } else { UI_MATTE_ACCENT_DIM };
    let dot_col = if active { UI_MATTE_TEXT_PRI } else { UI_MATTE_TEXT_DIM };

    const MAX_R2: i32 = (BOX_R + 1) * (BOX_R + 1);
    for dy in -BOX_R..=BOX_R {
        let py = cy + dy;
        if !(0..LCD_HEIGHT as i32).contains(&py) {
            continue;
        }
        let dy_q4 = dy << 4;
        let dy2 = dy * dy;
        let mut run_active = false;
        let mut run_x0 = 0i32;
        let mut run_x1 = 0i32;
        let mut run_col = bg;
        for dx in -BOX_R..=BOX_R {
            let px = cx + dx;
            if !(0..LCD_WIDTH as i32).contains(&px) {
                continue;
            }
            let r2 = dx * dx + dy2;
            if r2 > MAX_R2 {
                if run_active {
                    sink.fill_solid(run_x0 as u16, py as u16, run_x1 as u16, py as u16, run_col);
                    run_active = false;
                }
                continue;
            }
            let dx_q4 = dx << 4;
            let d_q4 = isqrt_u32((r2 << 8) as u32) as i32;
            let mut out = bg;

            // Layer 1: Clean matte circular center disc + 1 px machined rim (zero square outline)
            if d_q4 <= R_DISC_Q4 + 10 {
                let disc_cov = sdf_cov(d_q4 - R_DISC_Q4);
                if disc_cov > 0 {
                    let rim_cov = sdf_cov(R_RIM_IN_Q4 - d_q4);
                    let inner = blend_rgb565(disc_col, rim_col, rim_cov);
                    out = blend_rgb565(out, inner, disc_cov);
                }
            }

            // Layer 2 & 3: Smooth 270° track + proportional value progress arc with rounded SDF caps
            if d_q4 >= R_ARC_Q4 - HALF_T_Q4 - 12 && d_q4 <= R_ARC_Q4 + HALF_T_Q4 + 12 {
                let ang = atan2_clock_deg_q2(dx, dy);
                let ring_sd = (d_q4 - R_ARC_Q4).abs() - HALF_T_Q4;
                let t_sd = if (-540..=540).contains(&ang) {
                    ring_sd
                } else {
                    let vx0 = dx_q4 - P0_X;
                    let vy0 = dy_q4 - P0_Y;
                    let vx1 = dx_q4 - P1_X;
                    let vy1 = dy_q4 - P1_Y;
                    let d0 = isqrt_u32((vx0 * vx0 + vy0 * vy0) as u32) as i32;
                    let d1 = isqrt_u32((vx1 * vx1 + vy1 * vy1) as u32) as i32;
                    d0.min(d1) - HALF_T_Q4
                };
                let t_cov = sdf_cov(t_sd);
                if t_cov > 0 {
                    out = blend_rgb565(out, track_col, t_cov);
                }

                let v_sd = if pq == 0 {
                    let vx0 = dx_q4 - P0_X;
                    let vy0 = dy_q4 - P0_Y;
                    isqrt_u32((vx0 * vx0 + vy0 * vy0) as u32) as i32 - HALF_T_Q4
                } else if (-540..=theta_end_q2).contains(&ang) {
                    ring_sd
                } else {
                    let vx0 = dx_q4 - P0_X;
                    let vy0 = dy_q4 - P0_Y;
                    let vxv = dx_q4 - pv_x;
                    let vyv = dy_q4 - pv_y;
                    let d0 = isqrt_u32((vx0 * vx0 + vy0 * vy0) as u32) as i32;
                    let dv = isqrt_u32((vxv * vxv + vyv * vyv) as u32) as i32;
                    d0.min(dv) - HALF_T_Q4
                };
                let v_cov = sdf_cov(v_sd);
                if v_cov > 0 {
                    out = blend_rgb565(out, arc_col, v_cov);
                }
            }

            // Layer 4: Minimal anti-aliased radial indicator dot inside center disc
            if d_q4 <= R_DOT_Q4 + DOT_R_Q4 + 12 && d_q4 >= R_DOT_Q4 - DOT_R_Q4 - 12 {
                let ddx = dx_q4 - dot_x;
                let ddy = dy_q4 - dot_y;
                let dd_q4 = isqrt_u32((ddx * ddx + ddy * ddy) as u32) as i32;
                let dot_cov = sdf_cov(dd_q4 - DOT_R_Q4);
                if dot_cov > 0 {
                    out = blend_rgb565(out, dot_col, dot_cov);
                }
            }

            if out != bg {
                if run_active && out == run_col && px == run_x1 + 1 {
                    run_x1 = px;
                } else {
                    if run_active {
                        sink.fill_solid(run_x0 as u16, py as u16, run_x1 as u16, py as u16, run_col);
                    }
                    run_active = true;
                    run_x0 = px;
                    run_x1 = px;
                    run_col = out;
                }
            } else if run_active {
                sink.fill_solid(run_x0 as u16, py as u16, run_x1 as u16, py as u16, run_col);
                run_active = false;
            }
        }
        if run_active {
            sink.fill_solid(run_x0 as u16, py as u16, run_x1 as u16, py as u16, run_col);
        }
    }
}

/// Draws one clean matte anti-aliased rotary Quick Knob (`270°` SDF dial, zero boxes,
/// strict 3-size type hierarchy, tabular value spacing) — zero floating-point trig, zero DTCM.
#[inline(never)]
#[allow(clippy::too_many_arguments)]
#[allow(unused_unsafe)]
fn draw_rotary_knob_q10<S: LcdSink>(
    sink: &mut S,
    cx: u16,
    cy: u16,
    label: &[u8],
    value: &[u8],
    pct_q10: u16,
    accent: u16,
    active: bool,
    bg: u16,
) {
    unsafe {
        let x0 = cx.saturating_sub(38);
        let y0 = cy.saturating_sub(41);
        lcd_draw_rect(sink, x0, y0, 76, 86, bg);

        let mut lbl_buf = [b' '; 12];
        let ll = format_knob_label(label, &mut lbl_buf);
        if ll > 0 {
            let lw = measure_aa_text_width(&lbl_buf[..ll], 1);
            lcd_draw_bytes(
                sink,
                cx.saturating_sub(lw / 2),
                cy.saturating_sub(39),
                &lbl_buf[..ll],
                if active { UI_MATTE_TEXT_PRI } else { UI_MATTE_TEXT_DIM },
                bg,
                1,
            );
        }

        draw_rotary_dial_sdf(sink, cx as i32, cy as i32, pct_q10, accent, active, bg);

        let vl = value.len().min(10);
        if vl > 0 {
            let sc: u8 = if measure_aa_text_width(&value[..vl], 2) <= 72 { 2 } else { 1 };
            let vw = measure_aa_text_width(&value[..vl], sc);
            let vy = if sc == 2 { cy + 29 } else { cy + 31 };
            lcd_draw_bytes(
                sink,
                cx.saturating_sub(vw / 2),
                vy,
                &value[..vl],
                if active { UI_MATTE_TEXT_PRI } else { UI_MATTE_TEXT_SEC },
                bg,
                sc,
            );
        }
    }
}

#[inline]
#[allow(clippy::too_many_arguments)]
fn draw_rotary_knob<S: LcdSink>(
    sink: &mut S,
    cx: u16,
    cy: u16,
    label: &[u8],
    value: &[u8],
    pct: u8,
    accent: u16,
    active: bool,
    bg: u16,
) {
    draw_rotary_knob_q10(
        sink,
        cx,
        cy,
        label,
        value,
        (pct.min(100) as u16) * 10,
        accent,
        active,
        bg,
    );
}

/// Unified Full-Screen Precision Tuner across ALL view modes (`Rig View`, `Simplified`, `Custom`, `FSSD`).
/// Strictly `#[inline(never)]` to keep `render_ui_frame` stack flat.
#[inline(never)]
#[allow(unused_unsafe)]
fn render_fullscreen_tuner<S: LcdSink>(
    sink: &mut S,
    state: &LcdUiState<'_>,
    prev: &CachedUiState,
    redraw_all: bool,
) {
    const BG: u16 = rgb565(9, 11, 15);
    const TOP_BG: u16 = rgb565(18, 22, 28);
    const CARD_BG: u16 = rgb565(20, 25, 32);
    const BORDER: u16 = rgb565(46, 54, 66);
    const TROUGH: u16 = rgb565(28, 33, 42);
    const WHITE: u16 = 0xFFFF;
    const MUTED: u16 = rgb565(138, 148, 160);
    const CYAN: u16 = rgb565(64, 210, 232);
    const GREEN: u16 = rgb565(56, 212, 108);
    const AMBER: u16 = rgb565(245, 166, 35);
    const RED: u16 = rgb565(235, 64, 52);
    const NOTE_NAMES: [&[u8; 2]; 12] = [
        b"C ", b"C#", b"D ", b"D#", b"E ", b"F ", b"F#", b"G ", b"G#", b"A ", b"A#", b"B ",
    ];

    let has_note = state.tuner_midi_note < 12;
    let prev_has_note = prev.tuner_midi_note < 12;
    let cents = state.tuner_cents.clamp(-50, 50);
    let in_tune = has_note && cents.abs() <= 4;
    let was_in_tune = prev_has_note && prev.tuner_cents.abs() <= 4;
    let a4 = state.tuner_a4_hz.clamp(430, 450);
    let prev_a4 = prev.tuner_a4_hz.clamp(430, 450);
    let t_page = state.tuner_page & 1;
    let prev_t_page = prev.tuner_page & 1;
    let flat = state.tuner_flat_semitones.min(4);
    let prev_flat = prev.tuner_flat_semitones.min(4);
    let off_c = state.tuner_offset_cents.clamp(-50, 50);
    let prev_off_c = prev.tuner_offset_cents.clamp(-50, 50);

    unsafe {
        if redraw_all {
            lcd_draw_rect(sink, 0, 0, LCD_WIDTH, LCD_HEIGHT, BG);
            lcd_draw_rect(sink, 0, 0, LCD_WIDTH, 24, TOP_BG);
            lcd_draw_rect(sink, 0, 24, LCD_WIDTH, 1, BORDER);
            lcd_draw_bytes(sink, 8, 8, b"PRECISION TUNER", CYAN, TOP_BG, 1);

            lcd_draw_rect(sink, 0, 180, LCD_WIDTH, 1, BORDER);
            lcd_draw_rect(sink, 0, 181, LCD_WIDTH, 59, TOP_BG);
            lcd_draw_bytes(sink, 10, 226, b"[A] MUTE/BYP", MUTED, TOP_BG, 1);
            lcd_draw_bytes(sink, 256, 226, b"[B] EXIT", MUTED, TOP_BG, 1);
        }

        // Dynamic top A4 reference + flat transposition badge
        if redraw_all || a4 != prev_a4 || flat != prev_flat {
            lcd_draw_rect(sink, 128, 4, 122, 16, TOP_BG);
            let mut rbuf = *b"A4:440Hz";
            format_u16_pad(a4, &mut rbuf[3..6], 3);
            lcd_draw_bytes(sink, 168, 8, &rbuf, MUTED, TOP_BG, 1);
            if flat > 0 {
                const FLATS: [&[u8]; 4] = [b"b ", b"bb", b"3b", b"4b"];
                lcd_draw_bytes(sink, 134, 8, FLATS[(flat - 1) as usize], AMBER, TOP_BG, 1);
            }
        }

        // Mode badge in top bar
        if redraw_all || state.tuner_mode != prev.tuner_mode {
            let (m_txt, m_bg, m_fg): (&[u8], u16, u16) = match state.tuner_mode {
                2 => (b"MUTED", RED, WHITE),
                1 => (b"THRU", rgb565(20, 56, 36), GREEN),
                _ => (b"BYPASS", rgb565(18, 62, 74), CYAN),
            };
            lcd_draw_rect(sink, 254, 4, 58, 16, m_bg);
            let mx = 254 + (58u16.saturating_sub(measure_aa_text_width(m_txt, 1))) / 2;
            lcd_draw_bytes(sink, mx, 7, m_txt, m_fg, m_bg, 1);
        }

        // 3 knob-bound Quick-Knob cards (Page 1: Input / Ref Hz / Offset; Page 2: Output / Drop / In Gain)
        let deck_changed = redraw_all
            || t_page != prev_t_page
            || (t_page == 0
                && (state.tuner_input_src != prev.tuner_input_src
                    || a4 != prev_a4
                    || off_c != prev_off_c))
            || (t_page == 1
                && (state.tuner_mode != prev.tuner_mode
                    || flat != prev_flat
                    || state.global.input_level_db != prev.global.input_level_db));
        if deck_changed {
            for i in 0..3usize {
                let px = 6 + (i as u16) * 104;
                lcd_draw_rect(sink, px, 186, 100, 34, CARD_BG);
                draw_box_outline(sink, px, 186, 100, 34, 1, BORDER);
                const K_TAGS: [&[u8]; 3] = [b"K1", b"K2", b"K3"];
                lcd_draw_bytes(sink, px + 6, 191, K_TAGS[i], CYAN, CARD_BG, 1);
                if t_page == 0 {
                    match i {
                        0 => {
                            lcd_draw_bytes(sink, px + 24, 191, b"INPUT", MUTED, CARD_BG, 1);
                            let txt: &[u8] = if state.tuner_input_src == 1 {
                                b"USB  "
                            } else {
                                b"Inst "
                            };
                            lcd_draw_bytes(sink, px + 8, 204, txt, WHITE, CARD_BG, 1);
                        }
                        1 => {
                            lcd_draw_bytes(sink, px + 24, 191, b"REF HZ", MUTED, CARD_BG, 1);
                            let mut rbuf = *b"440Hz";
                            format_u16_pad(a4, &mut rbuf[0..3], 3);
                            lcd_draw_bytes(sink, px + 8, 204, &rbuf, WHITE, CARD_BG, 1);
                        }
                        _ => {
                            lcd_draw_bytes(sink, px + 24, 191, b"OFFSET", MUTED, CARD_BG, 1);
                            let mut obuf = *b"+00c";
                            if off_c == 0 {
                                obuf = *b"0c  ";
                            } else {
                                obuf[0] = if off_c < 0 { b'-' } else { b'+' };
                                let m = off_c.unsigned_abs();
                                obuf[1] = b'0' + (m / 10);
                                obuf[2] = b'0' + (m % 10);
                            }
                            lcd_draw_bytes(sink, px + 8, 204, &obuf, WHITE, CARD_BG, 1);
                        }
                    }
                } else {
                    match i {
                        0 => {
                            lcd_draw_bytes(sink, px + 24, 191, b"OUTPUT", MUTED, CARD_BG, 1);
                            let (txt, col) = match state.tuner_mode {
                                2 => (b"Mute  ", RED),
                                1 => (b"Thru  ", GREEN),
                                _ => (b"Bypass", CYAN),
                            };
                            lcd_draw_bytes(sink, px + 8, 204, txt, col, CARD_BG, 1);
                        }
                        1 => {
                            lcd_draw_bytes(sink, px + 24, 191, b"DROP", MUTED, CARD_BG, 1);
                            const DROPS: [&[u8]; 5] = [b"Std ", b"-1b ", b"-2bb", b"-3b ", b"-4b "];
                            lcd_draw_bytes(
                                sink,
                                px + 8,
                                204,
                                DROPS[flat as usize],
                                if flat > 0 { AMBER } else { WHITE },
                                CARD_BG,
                                1,
                            );
                        }
                        _ => {
                            lcd_draw_bytes(sink, px + 24, 191, b"IN GAIN", MUTED, CARD_BG, 1);
                            let mut gbuf = *b"+00dB";
                            format_signed_db(state.global.input_level_db.clamp(-20, 20), &mut gbuf);
                            lcd_draw_bytes(sink, px + 8, 204, &gbuf, WHITE, CARD_BG, 1);
                        }
                    }
                }
            }
            // Footer 2 live page dots + PARA page switch hint
            lcd_draw_rect(sink, 134, 224, 82, 12, TOP_BG);
            lcd_draw_rect(sink, 140, 228, 5, 5, if t_page == 0 { CYAN } else { BORDER });
            lcd_draw_rect(sink, 150, 228, 5, 5, if t_page == 1 { CYAN } else { BORDER });
            lcd_draw_bytes(
                sink,
                162,
                226,
                if t_page == 0 { b"PARA:P2" } else { b"PARA:P1" },
                MUTED,
                TOP_BG,
                1,
            );
        }

        if redraw_all
            || state.tuner_midi_note != prev.tuner_midi_note
            || state.tuner_octave != prev.tuner_octave
            || state.tuner_cents != prev.tuner_cents
            || in_tune != was_in_tune
        {
            lcd_draw_rect(sink, 12, 32, 296, 98, BG);
            let note_col = if !has_note {
                MUTED
            } else if in_tune {
                GREEN
            } else if cents.abs() <= 12 {
                CYAN
            } else {
                AMBER
            };
            let mut nbuf = *b"---";
            let nlen = if has_note {
                let nm = NOTE_NAMES[state.tuner_midi_note as usize];
                let oct = b'0' + (state.tuner_octave.clamp(0, 9) as u8);
                if nm[1] == b'#' {
                    nbuf = [nm[0], b'#', oct];
                    3
                } else {
                    nbuf = [nm[0], oct, b' '];
                    2
                }
            } else {
                2
            };
            let nw = measure_aa_text_width(&nbuf[..nlen], 4);
            let nx = 160u16.saturating_sub(nw / 2);
            lcd_draw_bytes(sink, nx, 56, &nbuf[..nlen], note_col, BG, 4);

            if has_note {
                let flat_col = if in_tune { GREEN } else if cents < -4 { AMBER } else { TROUGH };
                let sharp_col = if in_tune { GREEN } else if cents > 4 { AMBER } else { TROUGH };
                let chev_l: &[u8] = if in_tune { b">" } else { b">>" };
                let chev_r: &[u8] = if in_tune { b"<" } else { b"<<" };
                let cw_l = measure_aa_text_width(chev_l, 2);
                lcd_draw_bytes(sink, 114u16.saturating_sub(cw_l), 59, chev_l, flat_col, BG, 2);
                lcd_draw_bytes(sink, 206, 59, chev_r, sharp_col, BG, 2);

                if in_tune {
                    lcd_draw_rect(sink, 122, 98, 76, 18, rgb565(18, 54, 32));
                    draw_box_outline(sink, 122, 98, 76, 18, 1, GREEN);
                    let tw = measure_aa_text_width(b"IN TUNE", 1);
                    let tx = 122 + 76u16.saturating_sub(tw) / 2;
                    lcd_draw_bytes(sink, tx, 102, b"IN TUNE", GREEN, rgb565(18, 54, 32), 1);
                } else {
                    let mut cbuf = *b"+00c";
                    cbuf[0] = if cents < 0 { b'-' } else { b'+' };
                    let mag = cents.unsigned_abs();
                    cbuf[1] = b'0' + (mag / 10);
                    cbuf[2] = b'0' + (mag % 10);
                    let cw = measure_aa_text_width(&cbuf, 2);
                    lcd_draw_bytes(sink, 160u16.saturating_sub(cw / 2), 99, &cbuf, note_col, BG, 2);
                }
            } else {
                let pw = measure_aa_text_width(b"PLAY A NOTE", 1);
                lcd_draw_bytes(sink, 160u16.saturating_sub(pw / 2), 102, b"PLAY A NOTE", MUTED, BG, 1);
            }

            let seg_idx: i32 = if has_note { ((cents as i32) + 52) / 5 } else { -1 };
            let seg_idx = seg_idx.clamp(-1, 20);
            for s in 0..21i32 {
                let sx = 24 + (s as u16) * 13;
                let is_center = s == 10;
                let sh = if is_center { 26u16 } else { 18u16 };
                let sy = if is_center { 136u16 } else { 140u16 };
                let lit = has_note && (
                    (is_center && in_tune)
                    || (!in_tune && seg_idx < 10 && s >= seg_idx && s < 10)
                    || (!in_tune && seg_idx > 10 && s > 10 && s <= seg_idx)
                    || (s == seg_idx)
                );
                let col = if lit {
                    if is_center || in_tune {
                        GREEN
                    } else if (s - 10).abs() >= 6 {
                        RED
                    } else {
                        AMBER
                    }
                } else if is_center {
                    rgb565(64, 76, 90)
                } else {
                    TROUGH
                };
                lcd_draw_rect(sink, sx, sy, 10, sh, col);
            }
            if redraw_all {
                lcd_draw_bytes(sink, 20, 166, b"-50", MUTED, BG, 1);
                let zw = measure_aa_text_width(b"0", 1);
                lcd_draw_bytes(sink, 159u16.saturating_sub(zw / 2), 166, b"0", WHITE, BG, 1);
                lcd_draw_bytes(sink, 282, 166, b"+50", MUTED, BG, 1);
            }
        }
    }
}

/// Full Simplified Home Screen (`startup_view == STARTUP_VIEW_SIMPLIFIED` outside Stomp Mode):
/// Top slim bar + left active Amp/Module card + center 3 large circular rotary Quick Knobs +
/// bottom compact color-coded 12-slot FX chain strip. Strictly `#[inline(never)]`.
#[inline(never)]
#[allow(unused_unsafe)]
fn render_simplified_home<S: LcdSink>(
    sink: &mut S,
    state: &LcdUiState<'_>,
    prev: &CachedUiState,
    preset_name: &[u8; 13],
    redraw_all: bool,
) {
    const BG: u16 = UI_MATTE_BG;
    const TOP_BG: u16 = UI_MATTE_TOP;
    const CARD_BG: u16 = UI_MATTE_SURFACE;
    const BORDER: u16 = UI_MATTE_HAIRLINE;
    const WHITE: u16 = UI_MATTE_TEXT_PRI;
    const MUTED: u16 = UI_MATTE_TEXT_SEC;
    const CYAN: u16 = UI_MATTE_ACCENT;
    const AMBER: u16 = UI_MATTE_SEM_EDIT;
    const GREEN: u16 = UI_MATTE_SEM_OK;
    const RED: u16 = UI_MATTE_SEM_WARN;
    const BLUE: u16 = UI_MATTE_ACCENT;
    const CAT_COLORS: [u16; 12] = [
        rgb565(76, 175, 80), rgb565(171, 71, 188), rgb565(245, 130, 32),
        rgb565(229, 57, 53), rgb565(229, 57, 53), rgb565(232, 197, 71),
        rgb565(216, 67, 57), rgb565(38, 166, 154), rgb565(41, 182, 246),
        rgb565(67, 209, 88), rgb565(255, 112, 67), rgb565(156, 163, 175),
    ];

    let sel = (state.selected_block as usize).min(11);
    let sel_cat = (state.block_categories[sel] as usize).min(11);

    unsafe {
        if redraw_all
            || state.slot != prev.slot
            || *preset_name != prev.preset_name
            || state.preset_dirty != prev.preset_dirty
            || state.active_scene != prev.active_scene
            || state.clock_bpm != prev.clock_bpm
            || state.battery_pct != prev.battery_pct
            || state.bt_active != prev.bt_active
            || state.usb_configured != prev.usb_configured
        {
            lcd_draw_rect(sink, 0, 4, LCD_WIDTH, 22, TOP_BG);
            lcd_draw_rect(sink, 0, 26, LCD_WIDTH, 1, BORDER);
            let mut pbuf = [b'P', b'0', b'0', b'1', b' '];
            format_u16_pad(crate::normalize_preset_slot(state.slot), &mut pbuf[1..4], 3);
            if state.preset_dirty {
                pbuf[4] = b'*';
            }
            lcd_draw_bytes(sink, 6, 11, &pbuf, AMBER, TOP_BG, 1);
            lcd_draw_bytes(sink, 38, 11, &preset_name[..11], WHITE, TOP_BG, 1);

            let sc = state.active_scene.min(3);
            let sc_lbl = [b'S', b'1' + sc];
            lcd_draw_rect(sink, 112, 9, 22, 12, AMBER);
            lcd_draw_bytes(sink, 117, 11, &sc_lbl, BG, AMBER, 1);

            let mut bpm_buf = *b"120BPM";
            if state.clock_bpm >= 40 {
                format_u16_pad(state.clock_bpm.min(999), &mut bpm_buf[0..3], 3);
            } else {
                bpm_buf[0..3].copy_from_slice(b"---");
            }
            lcd_draw_bytes(sink, 144, 11, &bpm_buf, CYAN, TOP_BG, 1);
            lcd_draw_bytes(sink, 224, 11, b"BT", if state.bt_active { BLUE } else { BORDER }, TOP_BG, 1);
            lcd_draw_bytes(sink, 244, 11, b"USB", if state.usb_configured { GREEN } else { MUTED }, TOP_BG, 1);
            let mut bbuf = *b"100%";
            format_u16_pad(state.battery_pct.min(100) as u16, &mut bbuf[0..3], 3);
            lcd_draw_bytes(sink, 286, 11, &bbuf, if state.battery_pct <= 20 { RED } else { GREEN }, TOP_BG, 1);
        }

        if redraw_all
            || state.selected_block != prev.selected_block
            || state.selected_effect_id != prev.selected_effect_id
            || *state.selected_model_label != prev.selected_model_label
            || state.active_mask != prev.active_mask
        {
            let is_empty = ((state.empty_mask >> sel) & 1) != 0;
            let on = !is_empty && ((state.active_mask >> sel) & 1) != 0;
            let ccol = if is_empty { UI_MATTE_TEXT_DIM } else { UI_MATTE_TEXT_PRI };
            lcd_draw_rect(sink, 6, 36, 66, 136, CARD_BG);
            lcd_draw_rect(sink, 6, 36, 66, 1, BORDER);
            lcd_draw_rect(sink, 6, 171, 66, 1, BORDER);
            let icon_idx = if is_empty { crate::CATEGORY_COUNT } else { sel_cat };
            lcd_draw_icon_16x12(sink, 31, 52, &BLOCK_ICONS_16X12[icon_idx], if on { CYAN } else { UI_MATTE_TEXT_DIM }, CARD_BG);
            let tag = short_cat_tag(sel_cat);
            let tx = 39u16.saturating_sub(measure_aa_text_width(tag, 2) / 2);
            lcd_draw_bytes(sink, tx, 73, tag, ccol, CARD_BG, 2);

            let lbl_str = crate::decode_cstr(state.selected_model_label).trim();
            let fallback = crate::model_name(
                sel_cat,
                crate::effect_model_from_id(state.selected_effect_id, sel),
            ).1;
            let name_b = if !lbl_str.is_empty() { lbl_str.as_bytes() } else { fallback.as_bytes() };
            let mut m1 = [b' '; 9];
            copy_label(&mut m1, name_b);
            lcd_draw_bytes(sink, 12, 102, &m1, MUTED, CARD_BG, 1);
            if !is_empty && sel_cat == 4 {
                let ctag = amp_category_tag(crate::effect_model_from_id(state.selected_effect_id, sel));
                let cx = 39u16.saturating_sub(measure_aa_text_width(ctag, 1) / 2);
                lcd_draw_bytes(sink, cx, 118, ctag, CYAN, CARD_BG, 1);
            }
            let st_txt = if is_empty { b"Empty " } else if on { b"Active" } else { b"Bypass" };
            let st_col = if on { GREEN } else { UI_MATTE_TEXT_DIM };
            draw_aa_round_dot(sink, 15, 153, 30, if on { GREEN } else { UI_MATTE_TRACK }, CARD_BG);
            lcd_draw_bytes(sink, 22, 150, st_txt, st_col, CARD_BG, 1);
        }

        let knobs_changed = redraw_all
            || state.fssd_knobs != prev.fssd_knobs
            || state.active_knob_flash != prev.active_knob_flash;
        if knobs_changed {
            const CX: [u16; 3] = [115, 195, 275];
            let flash = state.active_knob_flash;
            for k in 0..3usize {
                let q = &state.fssd_knobs[k];
                let ll = (q.label_len as usize).min(12);
                let vl = (q.value_len as usize).min(10);
                let active = flash >= 3 || (flash as usize) == k;
                draw_rotary_knob(
                    sink,
                    CX[k],
                    96,
                    &q.label[..ll],
                    &q.value[..vl],
                    q.pct,
                    UI_MATTE_ACCENT,
                    active,
                    BG,
                );
            }
            lcd_draw_rect(sink, 76, 156, 238, 18, BG);
            lcd_draw_bytes(sink, 82, 161, b"K1-3:Knobs  PARA:Edit  EDIT:On/Off", UI_MATTE_TEXT_DIM, BG, 1);
        }

        if redraw_all
            || state.active_mask != prev.active_mask
            || state.empty_mask != prev.empty_mask
            || *state.order != prev.order
            || *state.block_categories != prev.block_categories
            || state.selected_block != prev.selected_block
        {
            lcd_draw_rect(sink, 0, 180, LCD_WIDTH, 1, BORDER);
            lcd_draw_rect(sink, 0, 181, LCD_WIDTH, 59, TOP_BG);
            for pos in 0..12usize {
                let bx = 4 + (pos as u16) * 26;
                let by = 189u16;
                let slot = (state.order[pos] as usize).min(11);
                let cat = (state.block_categories[slot] as usize).min(11);
                let is_empty = ((state.empty_mask >> slot) & 1) != 0;
                let on = !is_empty && ((state.active_mask >> slot) & 1) != 0;
                let is_sel = slot == sel;
                let dot_col = if is_empty { UI_MATTE_TRACK_DIM } else if on { CAT_COLORS[cat] } else { UI_MATTE_TRACK };
                let tbg = if is_sel { UI_MATTE_SURFACE_HI } else if on { CARD_BG } else { BG };
                lcd_draw_rect(sink, bx, by, 24, 42, tbg);
                lcd_draw_rect(sink, bx, by, 24, if is_sel { 2 } else { 1 }, if is_sel { WHITE } else { dot_col });
                let tag = short_cat_tag(cat);
                let show = tag.len().min(3);
                let tx = bx + (24u16.saturating_sub(measure_aa_text_width(&tag[..show], 1))) / 2;
                lcd_draw_bytes(
                    sink,
                    tx,
                    by + 14,
                    &tag[..show],
                    if is_empty { UI_MATTE_TRACK } else if on { WHITE } else { UI_MATTE_TEXT_DIM },
                    tbg,
                    1,
                );
                lcd_draw_rect(sink, bx + 10, by + 32, 4, 4, if on { dot_col } else { UI_MATTE_TRACK_DIM });
            }
        }
    }
}

/// Compact 3-letter flash `.rodata` category tag for the 16 built-in Whitebox AMP models.
pub const fn amp_category_tag(model: usize) -> &'static [u8] {
    match crate::whitebox::amp_category(model) {
        crate::whitebox::AmpCategory::Clean => b"CLN",
        crate::whitebox::AmpCategory::Crunch => b"CRN",
        crate::whitebox::AmpCategory::HighGain => b"HIG",
        crate::whitebox::AmpCategory::Bass => b"BSS",
        crate::whitebox::AmpCategory::Acoustic => b"ACO",
    }
}

/// Unified Simplified Stomp Edit screen (`UiPage::Home` when
/// `startup_view == STARTUP_VIEW_SIMPLIFIED && footswitch_mode == 1`):
/// - Top bar (`y=0..26`): top-edge split meter + Patch ID/Name + `STOMP` pill + status/battery
/// - Mid zone (`y=28..108`): clean 2x6 (12-block) simplified chain grid with highlighted selection
/// - Bottom zone (`y=110..239`): 3 smooth AA rotary Quick Knobs bound to `selected_block`'s top 3 params
#[inline(never)]
#[allow(unused_unsafe)]
fn render_simplified_stomp_inline<S: LcdSink>(
    sink: &mut S,
    state: &LcdUiState<'_>,
    prev: &CachedUiState,
    preset_name: &[u8; 13],
    redraw_all: bool,
) {
    const BG: u16 = UI_MATTE_BG;
    const TOP_BG: u16 = UI_MATTE_TOP;
    const CARD_BG: u16 = UI_MATTE_SURFACE;
    const BORDER: u16 = UI_MATTE_HAIRLINE;
    const WHITE: u16 = UI_MATTE_TEXT_PRI;
    const MUTED: u16 = UI_MATTE_TEXT_SEC;
    const DIM: u16 = UI_MATTE_TEXT_DIM;
    const CYAN: u16 = UI_MATTE_ACCENT;
    const AMBER: u16 = UI_MATTE_SEM_EDIT;
    const GREEN: u16 = UI_MATTE_SEM_OK;
    const RED: u16 = UI_MATTE_SEM_WARN;
    const CAT_COLORS: [u16; 12] = [
        rgb565(76, 175, 80), rgb565(171, 71, 188), rgb565(245, 130, 32),
        rgb565(229, 57, 53), rgb565(229, 57, 53), rgb565(232, 197, 71),
        rgb565(216, 67, 57), rgb565(38, 166, 154), rgb565(41, 182, 246),
        rgb565(67, 209, 88), rgb565(255, 112, 67), rgb565(156, 163, 175),
    ];

    let sel = (state.selected_block as usize).min(11);
    let sel_cat = (state.block_categories[sel] as usize).min(11);
    let is_empty = ((state.empty_mask >> sel) & 1) != 0;
    let descs = crate::effect_param_descs(state.selected_effect_id, sel);

    unsafe {
        if redraw_all {
            lcd_draw_rect(sink, 0, 0, LCD_WIDTH, LCD_HEIGHT, BG);
        }
        // Top-edge split meter (`y=0..3`)
        draw_top_edge_meter(
            sink,
            state.input_meter_level,
            state.input_meter_peak,
            state.input_meter_clip,
            state.meter_level,
            state.output_meter_peak,
            state.meter_clip,
        );
        if redraw_all
            || state.slot != prev.slot
            || *preset_name != prev.preset_name
            || state.preset_dirty != prev.preset_dirty
            || state.battery_pct != prev.battery_pct
            || state.bt_active != prev.bt_active
            || state.usb_configured != prev.usb_configured
        {
            lcd_draw_rect(sink, 0, 4, LCD_WIDTH, 22, TOP_BG);
            lcd_draw_rect(sink, 0, 26, LCD_WIDTH, 1, BORDER);
            let mut pbuf = [b'P', b'0', b'0', b'1', b' '];
            format_u16_pad(crate::normalize_preset_slot(state.slot), &mut pbuf[1..4], 3);
            if state.preset_dirty {
                pbuf[4] = b'*';
            }
            lcd_draw_bytes(sink, 6, 10, &pbuf, AMBER, TOP_BG, 1);
            let mut full_name = [b' '; 18];
            let mut fname_len = 0usize;
            for &b in state.preset_name.iter().take(18) {
                full_name[fname_len] = if (0x20..=0x7E).contains(&b) { b } else { b' ' };
                fname_len += 1;
            }
            while fname_len > 0 && full_name[fname_len - 1] == b' ' {
                fname_len -= 1;
            }
            if fname_len == 0 {
                let n = preset_name.len().min(13);
                full_name[..n].copy_from_slice(&preset_name[..n]);
                fname_len = n;
                while fname_len > 0 && full_name[fname_len - 1] == b' ' {
                    fname_len -= 1;
                }
            }
            while fname_len > 0 && measure_aa_text_width(&full_name[..fname_len], 1) > 128 {
                fname_len -= 1;
            }
            let name_slice = &full_name[..fname_len];
            let name_w = measure_aa_text_width(name_slice, 1);
            lcd_draw_bytes(sink, 38, 10, name_slice, WHITE, TOP_BG, 1);
            let pill_x = (38 + name_w + 8).clamp(122, 174);
            lcd_draw_rect(sink, pill_x, 8, 42, 13, AMBER);
            let sw = measure_aa_text_width(b"STOMP", 1);
            lcd_draw_bytes(sink, (pill_x + 21).saturating_sub(sw / 2), 10, b"STOMP", BG, AMBER, 1);
            lcd_draw_bytes(sink, 224, 10, b"BT", if state.bt_active { CYAN } else { BORDER }, TOP_BG, 1);
            lcd_draw_bytes(sink, 244, 10, b"USB", if state.usb_configured { GREEN } else { DIM }, TOP_BG, 1);
            let mut bbuf = *b"100%";
            format_u16_pad(state.battery_pct.min(100) as u16, &mut bbuf[0..3], 3);
            lcd_draw_bytes(sink, 282, 10, &bbuf, if state.battery_pct <= 20 { RED } else { GREEN }, TOP_BG, 1);
        }

        // Mid zone (`y=28..108`): clean 2x6 simplified 12-block chain grid
        if redraw_all
            || state.active_mask != prev.active_mask
            || state.empty_mask != prev.empty_mask
            || *state.order != prev.order
            || *state.block_categories != prev.block_categories
            || state.selected_block != prev.selected_block
        {
            lcd_draw_rect(sink, 0, 27, LCD_WIDTH, 82, BG);
            for pos in 0..12usize {
                let row = pos / 6;
                let col = pos % 6;
                let bx = 6 + (col as u16) * 52;
                let by = if row == 0 { 32u16 } else { 71u16 };
                let bw = 46u16;
                let bh = 33u16;
                if col > 0 {
                    lcd_draw_rect(sink, bx - 6, by + 16, 6, 1, UI_MATTE_TRACK);
                }
                let slot = (state.order[pos] as usize).min(11);
                let cat = (state.block_categories[slot] as usize).min(11);
                let emp = ((state.empty_mask >> slot) & 1) != 0;
                let on = !emp && ((state.active_mask >> slot) & 1) != 0;
                let is_sel = slot == sel;
                let accent = if emp { UI_MATTE_TRACK_DIM } else if on { CAT_COLORS[cat] } else { UI_MATTE_TRACK };
                let tbg = if is_sel { UI_MATTE_SURFACE_HI } else if on { CARD_BG } else { BG };
                lcd_draw_rect(sink, bx, by, bw, bh, tbg);
                lcd_draw_rect(sink, bx, by, bw, 2, accent);
                if is_sel {
                    draw_box_outline(sink, bx, by, bw, bh, 1, WHITE);
                } else {
                    draw_box_outline(sink, bx, by, bw, bh, 1, BORDER);
                }
                let tag = short_cat_tag(cat);
                let tw = measure_aa_text_width(tag, 1);
                let tx = bx + (bw.saturating_sub(tw)) / 2;
                lcd_draw_bytes(
                    sink,
                    tx,
                    by + 9,
                    tag,
                    if emp { UI_MATTE_TRACK } else if on { WHITE } else { DIM },
                    tbg,
                    1,
                );
                lcd_draw_rect(sink, bx + (bw / 2) - 2, by + 24, 4, 3, if on { accent } else { UI_MATTE_TRACK_DIM });
            }
            lcd_draw_rect(sink, 0, 109, LCD_WIDTH, 1, BORDER);
        }

        // Bottom zone (`y=110..239`): selected block header + 3 AA rotary Quick Knobs + hint
        let knobs_dirty = redraw_all
            || state.selected_block != prev.selected_block
            || state.selected_effect_id != prev.selected_effect_id
            || *state.selected_model_label != prev.selected_model_label
            || *state.block_params != prev.block_params
            || state.active_mask != prev.active_mask;
        if knobs_dirty {
            lcd_draw_rect(sink, 0, 110, LCD_WIDTH, 130, BG);
            let tag = short_cat_tag(sel_cat);
            lcd_draw_bytes(sink, 10, 114, tag, CYAN, BG, 1);
            let mut tx = 10 + measure_aa_text_width(tag, 1) + 6;
            if !is_empty && sel_cat == 4 {
                let ctag = amp_category_tag(crate::effect_model_from_id(state.selected_effect_id, sel));
                lcd_draw_bytes(sink, tx, 114, ctag, AMBER, BG, 1);
                tx += measure_aa_text_width(ctag, 1) + 6;
            }
            let lbl_str = crate::decode_cstr(state.selected_model_label).trim();
            let fallback = crate::model_name(
                sel_cat,
                crate::effect_model_from_id(state.selected_effect_id, sel),
            ).1;
            let name_b = if is_empty {
                b"Empty slot".as_slice()
            } else if !lbl_str.is_empty() {
                lbl_str.as_bytes()
            } else {
                fallback.as_bytes()
            };
            let max_c = name_b.len().min(18);
            lcd_draw_bytes(sink, tx, 114, &name_b[..max_c], WHITE, BG, 1);

            let total_pages = descs.len().div_ceil(3).max(1);
            let mut pg = *b"P1/1";
            pg[3] = b'1' + (total_pages.saturating_sub(1).min(8) as u8);
            lcd_draw_bytes(sink, 286, 114, &pg, MUTED, BG, 1);

            if is_empty || descs.is_empty() {
                let msg = b"Empty slot - PRESS:Full to pick effect";
                let mw = measure_aa_text_width(msg, 1);
                lcd_draw_bytes(sink, 160u16.saturating_sub(mw / 2), 166, msg, DIM, BG, 1);
            } else {
                const CX: [u16; 3] = [58, 160, 262];
                for k in 0..3usize {
                    if let Some(d) = descs.get(k) {
                        let val = read_desc_param_val(d, state.selected_effect_id, sel, state.block_params);
                        let span = (d.max - d.min).max(1.0e-5);
                        let pct_q10: u16 = if d.unit == crate::ParamUnit::Toggle {
                            if val > (d.min + span * 0.5) { 1000 } else { 0 }
                        } else if d.step >= 1.0 && span <= 16.0 {
                            let max_idx = (span / d.step + 0.5) as i32;
                            let step_idx = (((val - d.min) / d.step) + 0.5) as i32;
                            ((step_idx.clamp(0, max_idx) * 1000) / max_idx.max(1)) as u16
                        } else {
                            (((val - d.min) / span).clamp(0.0, 1.0) * 1000.0 + 0.5) as u16
                        };
                        let mut tmp = [0u8; 16];
                        let tn = crate::format_param_value(d, val, sel_cat, &mut tmp);
                        let trimmed = tmp[..tn]
                            .iter()
                            .position(|&c| c != b' ')
                            .map(|s| &tmp[s..tn])
                            .unwrap_or(&tmp[..tn]);
                        draw_rotary_knob_q10(
                            sink,
                            CX[k],
                            168,
                            d.name.as_bytes(),
                            trimmed,
                            pct_q10,
                            CYAN,
                            true,
                            BG,
                        );
                    }
                }
            }
            let hint = b"PARA:Block  PRESS:Full  BACK:Stomp";
            let hw = measure_aa_text_width(hint, 1);
            lcd_draw_bytes(sink, 160u16.saturating_sub(hw / 2), 226, hint, DIM, BG, 1);
        }
    }
}

/// Rotary Quick-Knob Block Edit screen (`UiPage::BlockParams` in `Simplified` mode):
/// Renders 3 large circular rotary knobs mapped 1:1 to hardware K1–K3 across paged groups
/// (`Page 1`, `Page 2`, ...) with page indicator dots. Strictly `#[inline(never)]`.
#[inline(never)]
#[allow(clippy::too_many_arguments)]
#[allow(unused_unsafe)]
fn render_block_params_rotary<S: LcdSink>(
    sink: &mut S,
    state: &LcdUiState<'_>,
    prev: &CachedUiState,
    sel: usize,
    sel_cat: usize,
    _block_col: u16,
    descs: &[crate::BlockParamDesc],
    cursor: usize,
    force_redraw: bool,
) {
    const BG: u16 = UI_MATTE_BG;
    const TOP_BG: u16 = UI_MATTE_TOP;
    const BORDER: u16 = UI_MATTE_HAIRLINE;
    const MUTED: u16 = UI_MATTE_TEXT_SEC;
    const DIM: u16 = UI_MATTE_TEXT_DIM;
    const ACCENT: u16 = UI_MATTE_ACCENT;
    const EDIT_ACCENT: u16 = UI_MATTE_SEM_EDIT;

    let count = descs.len();
    let page_idx = cursor / 3;
    let total_pages = count.div_ceil(3).max(1);
    let page_base = page_idx * 3;
    let prev_page = (prev.param_cursor as usize) / 3;
    let cur_route = state.block_routes[sel].min(2);
    let prev_route = prev.block_routes[sel].min(2);
    let needs_draw = force_redraw
        || page_idx != prev_page
        || cursor != (prev.param_cursor as usize)
        || state.param_editing != prev.param_editing
        || cur_route != prev_route
        || *state.block_params != prev.block_params;

    if !needs_draw {
        return;
    }

    unsafe {
        if force_redraw || page_idx != prev_page {
            lcd_draw_rect(sink, 0, 64, LCD_WIDTH, 176, BG);
        }
        // Plain typographic route indicator (zero bordered box / non-interactive pill clutter).
        let eff_route = if sel_cat == crate::CAT_USB_FX_LOOP { 0 } else { cur_route };
        let route_txt: &[u8] = match eff_route {
            1 => b"Route: L only",
            2 => b"Route: R only",
            _ => b"Route: L+R   ",
        };
        lcd_draw_rect(sink, 10, 66, 120, 12, BG);
        lcd_draw_bytes(sink, 12, 68, route_txt, MUTED, BG, 1);

        const CX: [u16; 3] = [58, 160, 262];
        let focus_accent = if state.param_editing { EDIT_ACCENT } else { ACCENT };
        for k in 0..3usize {
            let idx = page_base + k;
            if let Some(d) = descs.get(idx) {
                let val = read_desc_param_val(d, state.selected_effect_id, sel, state.block_params);
                let span = (d.max - d.min).max(1.0e-5);
                // Evenly stepped arc fill for discrete selectors; smooth proportional fill for continuous.
                let pct_q10: u16 = if d.unit == crate::ParamUnit::Toggle {
                    if val > (d.min + span * 0.5) { 1000 } else { 0 }
                } else if d.step >= 1.0 && span <= 16.0 {
                    let max_idx = (span / d.step + 0.5) as i32;
                    let step_idx = (((val - d.min) / d.step) + 0.5) as i32;
                    ((step_idx.clamp(0, max_idx) * 1000) / max_idx.max(1)) as u16
                } else {
                    (((val - d.min) / span).clamp(0.0, 1.0) * 1000.0 + 0.5) as u16
                };
                let mut tmp = [0u8; 16];
                let tn = crate::format_param_value(d, val, sel_cat, &mut tmp);
                let trimmed = tmp[..tn]
                    .iter()
                    .position(|&c| c != b' ')
                    .map(|s| &tmp[s..tn])
                    .unwrap_or(&tmp[..tn]);
                let is_cur = idx == cursor;
                let knob_accent = if is_cur { focus_accent } else { UI_MATTE_ACCENT_DIM };
                draw_rotary_knob_q10(
                    sink,
                    CX[k],
                    122,
                    d.name.as_bytes(),
                    trimmed,
                    pct_q10,
                    knob_accent,
                    is_cur,
                    BG,
                );
                let ktag = [b'K', b'1' + (k as u8)];
                let kw = measure_aa_text_width(&ktag, 1);
                lcd_draw_rect(sink, CX[k].saturating_sub(12), 172, 24, 12, BG);
                lcd_draw_bytes(
                    sink,
                    CX[k].saturating_sub(kw / 2),
                    173,
                    &ktag,
                    if is_cur { focus_accent } else { DIM },
                    BG,
                    1,
                );
            } else {
                lcd_draw_rect(sink, CX[k].saturating_sub(38), 82, 76, 102, BG);
            }
        }

        lcd_draw_rect(sink, 0, 189, LCD_WIDTH, 22, BG);
        let mut pg = *b"< P1/1 >";
        pg[3] = b'1' + (page_idx.min(8) as u8);
        pg[5] = b'1' + (total_pages.saturating_sub(1).min(8) as u8);
        lcd_draw_bytes(sink, 14, 195, &pg, MUTED, BG, 1);
        draw_aa_page_dots(
            sink,
            160,
            198,
            total_pages,
            page_idx,
            focus_accent,
            UI_MATTE_TRACK,
            BG,
        );

        lcd_draw_rect(sink, 0, 213, LCD_WIDTH, 1, BORDER);
        lcd_draw_rect(sink, 0, 214, LCD_WIDTH, 26, TOP_BG);
        lcd_draw_bytes(sink, 10, 223, b"K1-3:Edit  PARA:Model  Push:Page  BACK", DIM, TOP_BG, 1);
    }
}

/// Renders the dedicated `UiPage::QuickKnobMenu` sub-menu (`12` rows: Rig K1..K3, Simp K1..K3,
/// Cust K1..K3, and Reset Rig / Simp / Cust). Strictly `#[inline(never)]` for tight stack budgets.
#[inline(never)]
#[allow(unused_unsafe)]
fn render_quick_knob_menu<S: LcdSink>(
    sink: &mut S,
    state: &LcdUiState<'_>,
    prev: &CachedUiState,
    redraw_all: bool,
) {
    const BG: u16 = rgb565(11, 13, 16);
    const CARD_BG: u16 = rgb565(22, 26, 33);
    const ROW_SEL_BG: u16 = rgb565(30, 38, 48);
    const EDIT_BG: u16 = rgb565(52, 40, 18);
    const BORDER: u16 = rgb565(46, 54, 66);
    const WHITE: u16 = 0xFFFF;
    const MUTED: u16 = rgb565(138, 148, 160);
    const CYAN: u16 = rgb565(64, 210, 232);
    const AMBER: u16 = rgb565(245, 166, 35);
    const GREEN: u16 = rgb565(56, 212, 108);

    const LABELS: [&[u8]; QUICK_KNOB_MENU_ITEMS] = [
        b"Rig K1    ",
        b"Rig K2    ",
        b"Rig K3    ",
        b"Simp K1   ",
        b"Simp K2   ",
        b"Simp K3   ",
        b"Cust K1   ",
        b"Cust K2   ",
        b"Cust K3   ",
        b"Reset Rig ",
        b"Reset Simp",
        b"Reset Cust",
    ];

    let cursor = (state.global_eq_cursor as usize).min(QUICK_KNOB_MENU_ITEMS - 1);
    let prev_cursor = (prev.global_eq_cursor as usize).min(QUICK_KNOB_MENU_ITEMS - 1);
    let visible = 5usize;
    let scroll = cursor.saturating_sub(visible - 1);
    let prev_scroll = prev_cursor.saturating_sub(visible - 1);
    let empty_eids = [crate::EFFECT_ID_EMPTY; 12];
    let eids = state.custom_eids.unwrap_or(&empty_eids);
    let sel = (state.selected_block as usize).min(11);
    let values_changed = state.global.home_quick_knobs != prev.global.home_quick_knobs
        || state.global.fssd_quick_knobs != prev.global.fssd_quick_knobs
        || state.custom_lcd.content_hash() != prev.custom_lcd_hash
        || state.selected_block != prev.selected_block;

    unsafe {
        if redraw_all {
            lcd_draw_rect(sink, 0, 27, LCD_WIDTH, LCD_HEIGHT - 27, BG);
        }
        for row in 0..visible {
            let idx = scroll + row;
            if idx >= QUICK_KNOB_MENU_ITEMS {
                break;
            }
            let y = 34 + (row as u16) * 34;
            let is_cur = idx == cursor;
            let was_cur = !redraw_all && idx == prev_cursor;
            let editing_this = is_cur && state.param_editing;
            let row_bg = if editing_this {
                EDIT_BG
            } else if is_cur {
                ROW_SEL_BG
            } else {
                CARD_BG
            };
            let bg_changed = redraw_all
                || scroll != prev_scroll
                || (is_cur != was_cur)
                || ((is_cur || was_cur) && state.param_editing != prev.param_editing);

            if bg_changed {
                lcd_draw_rect(sink, 8, y, 304, 30, row_bg);
                if is_cur {
                    draw_box_outline(
                        sink,
                        8,
                        y,
                        304,
                        30,
                        1,
                        if editing_this { AMBER } else { CYAN },
                    );
                }
                if row < 3 && idx < 9 {
                    let ktag = [b'K', b'1' + (row as u8)];
                    lcd_draw_bytes(sink, 14, y + 11, &ktag, AMBER, row_bg, 1);
                }
                lcd_draw_bytes(sink, 36, y + 8, LABELS[idx], WHITE, row_bg, 2);
            }

            if bg_changed || values_changed {
                let pill_x = 166u16;
                let pill_w = 138u16;
                let pill_bg = if editing_this {
                    AMBER
                } else if idx >= 9 {
                    rgb565(24, 42, 34)
                } else {
                    rgb565(14, 18, 24)
                };
                let pill_fg = if editing_this {
                    BG
                } else if idx >= 9 {
                    GREEN
                } else {
                    CYAN
                };
                lcd_draw_rect(sink, pill_x, y + 5, pill_w, 20, pill_bg);
                draw_box_outline(sink, pill_x, y + 5, pill_w, 20, 1, if editing_this { AMBER } else { BORDER });

                let mut vbuf = [b' '; 10];
                let vlen = if idx < 3 {
                    format_quick_knob_menu_label(state.global.home_quick_knobs[idx], eids, sel, &mut vbuf)
                } else if idx < 6 {
                    format_quick_knob_menu_label(state.global.fssd_quick_knobs[idx - 3], eids, sel, &mut vbuf)
                } else if idx < 9 {
                    format_quick_knob_menu_label(state.custom_lcd.knob_targets[idx - 6], eids, sel, &mut vbuf)
                } else {
                    let s = b"RESET >";
                    vbuf[..s.len()].copy_from_slice(s);
                    s.len()
                };
                let scale: u8 = if vlen <= 9 && (vlen as u16 * 12) <= (pill_w - 8) { 2 } else { 1 };
                let tw = (vlen as u16) * 6 * (scale as u16);
                let tx = pill_x + (pill_w.saturating_sub(tw)) / 2;
                let ty = y + 5 + (20u16.saturating_sub(8 * scale as u16)) / 2;
                lcd_draw_bytes(sink, tx, ty, &vbuf[..vlen], pill_fg, pill_bg, scale);
            }
        }

        if redraw_all || cursor != prev_cursor {
            lcd_draw_rect(sink, 0, 212, LCD_WIDTH, 28, CARD_BG);
            lcd_draw_rect(sink, 0, 212, LCD_WIDTH, 1, BORDER);
            lcd_draw_bytes(sink, 8, 222, b"PARA:Sel/Edit  K1-3:Step  BACK:Sys", MUTED, CARD_BG, 1);
            let mut cbuf = *b"01/12";
            format_u16_pad((cursor + 1) as u16, &mut cbuf[0..2], 2);
            lcd_draw_bytes(sink, 280, 222, &cbuf, AMBER, CARD_BG, 1);
        }
    }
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

#[inline]
const fn custom_palette_color(idx: u8, accent: u16) -> u16 {
    match idx & 0x0F {
        0 => accent,
        1 => rgb565(64, 210, 232),  // Cyan
        2 => rgb565(56, 212, 108),  // Green
        3 => rgb565(245, 166, 35),  // Amber
        4 => rgb565(235, 64, 52),   // Red
        5 => rgb565(88, 166, 255),  // Blue
        6 => 0xFFFF,                // White
        7 => rgb565(138, 148, 160), // Muted
        8 => rgb565(236, 64, 122),  // Magenta
        9 => rgb565(245, 130, 32),  // Orange
        10 => rgb565(38, 166, 154), // Teal
        11 => rgb565(171, 71, 188), // Violet
        12 => rgb565(232, 197, 71), // Gold
        13 => rgb565(120, 220, 160),// Mint
        14 => rgb565(255, 112, 67), // Coral
        _ => rgb565(200, 210, 224), // Silver
    }
}

/// Renders the user-customizable `CustomLcdLayout` v2 (`OGL2`) across all 3 screens
/// (`0 = Home`, `1 = FX Edit`, `2 = Stomp Deck / FSSD`) and all 18 widget kinds (`0..=17`),
/// respecting `z_order`, `page`, `hidden`, `font_scale`, `align`, `fill`, `border`, and `radius`.
/// Strictly `#[inline(never)]` to keep `render_ui_frame` / `firmware_main` stack usage minimal.
#[inline(never)]
#[allow(unused_unsafe)]
pub fn render_custom_lcd_page<S: LcdSink>(
    sink: &mut S,
    state: &LcdUiState<'_>,
    preset_name: &[u8; 13],
    redraw_all: bool,
) {
    render_custom_lcd_page_cached(sink, None, state, preset_name, redraw_all);
}

#[inline]
fn fnv_u8(h: &mut u32, b: u8) {
    *h ^= b as u32;
    *h = h.wrapping_mul(0x0100_0193);
}

#[inline]
fn fnv_bytes(h: &mut u32, bytes: &[u8]) {
    for &b in bytes {
        fnv_u8(h, b);
    }
}

#[inline]
fn hash_quick_knob_view(h: &mut u32, q: &QuickKnobView) {
    fnv_u8(h, q.label_len);
    let ll = (q.label_len as usize).min(q.label.len());
    fnv_bytes(h, &q.label[..ll]);
    fnv_u8(h, q.value_len);
    let vl = (q.value_len as usize).min(q.value.len());
    fnv_bytes(h, &q.value[..vl]);
    fnv_u8(h, q.pct);
    fnv_u8(h, u8::from(q.accent_amber));
}

#[inline]
fn widget_rects_overlap(ax0: u16, ay0: u16, ax1: u16, ay1: u16, bx0: u16, by0: u16, bx1: u16, by1: u16) -> bool {
    ax0 < bx1 && bx0 < ax1 && ay0 < by1 && by0 < ay1
}

#[inline]
fn widget_effective_rect(w: &crate::LcdWidget, kind: crate::LcdWidgetKind) -> (u16, u16, u16, u16) {
    let x = w.x.min(LCD_WIDTH - 1);
    let y = w.y.min(LCD_HEIGHT - 1);
    let rw = w.w.min(LCD_WIDTH - x);
    let rh = w.h.min(LCD_HEIGHT - y);
    if kind == crate::LcdWidgetKind::RotaryKnob {
        let cx = (x + rw / 2).clamp(38, LCD_WIDTH - 38);
        let cy = (y + rh / 2).clamp(40, LCD_HEIGHT - 44);
        let rx0 = cx.saturating_sub(38).min(x);
        let ry0 = cy.saturating_sub(41).min(y);
        let rx1 = cx.saturating_add(38).max(x.saturating_add(rw)).min(LCD_WIDTH);
        let ry1 = cy.saturating_add(45).max(y.saturating_add(rh)).min(LCD_HEIGHT);
        (rx0, ry0, rx1, ry1)
    } else {
        (x, y, x.saturating_add(rw), y.saturating_add(rh))
    }
}

#[inline(never)]
#[allow(unused_unsafe)]
fn render_custom_lcd_page_cached<S: LcdSink>(
    sink: &mut S,
    mut widget_cache: Option<(&mut [u32; crate::CUSTOM_LCD_MAX_WIDGETS], &mut u16)>,
    state: &LcdUiState<'_>,
    preset_name: &[u8; 13],
    redraw_all: bool,
) {
    let layout = state.custom_lcd;
    let bg = layout.bg_rgb565;
    let accent = if layout.accent_rgb565 != 0 {
        layout.accent_rgb565
    } else {
        rgb565(64, 210, 232)
    };
    const CARD: u16 = rgb565(18, 22, 28);
    const BORDER: u16 = rgb565(46, 54, 66);
    const WHITE: u16 = 0xFFFF;
    const MUTED: u16 = rgb565(138, 148, 160);
    const GREEN: u16 = rgb565(56, 212, 108);
    const AMBER: u16 = rgb565(245, 166, 35);
    const RED: u16 = rgb565(235, 64, 52);
    const BLUE: u16 = rgb565(88, 166, 255);
    const TROUGH: u16 = rgb565(8, 10, 13);
    const CAT_COLORS: [u16; 12] = [
        rgb565(76, 175, 80),
        rgb565(171, 71, 188),
        rgb565(245, 130, 32),
        rgb565(229, 57, 53),
        rgb565(229, 57, 53),
        rgb565(232, 197, 71),
        rgb565(216, 67, 57),
        rgb565(38, 166, 154),
        rgb565(41, 182, 246),
        rgb565(67, 209, 88),
        rgb565(255, 112, 67),
        rgb565(156, 163, 175),
    ];
    const NOTE_NAMES: [&[u8; 2]; 12] = [
        b"C ", b"C#", b"D ", b"D#", b"E ", b"F ", b"F#", b"G ", b"G#", b"A ", b"A#", b"B ",
    ];

    let active_page: u8 = if state.page == UiPage::BlockParams {
        (state.param_cursor / 3).min(6)
    } else {
        0
    };

    // Sort widget indices by `z_order` ascending (16-byte stack insertion sort).
    let count = (layout.widget_count as usize).min(crate::CUSTOM_LCD_MAX_WIDGETS);
    let mut order_idx = [0u8; crate::CUSTOM_LCD_MAX_WIDGETS];
    for i in 0..count {
        order_idx[i] = i as u8;
    }
    for i in 1..count {
        let key = order_idx[i];
        let kz = layout.widgets[key as usize].z_order;
        let mut j = i;
        while j > 0 && layout.widgets[order_idx[j - 1] as usize].z_order > kz {
            order_idx[j] = order_idx[j - 1];
            j -= 1;
        }
        order_idx[j] = key;
    }

    let resolve_single = |target_id: u8| -> QuickKnobView {
        if let (Some(eids), Some(params)) = (state.custom_eids, state.custom_params) {
            build_custom_quick_knobs(
                [target_id, 0, 0],
                state.global.output_vol,
                state.clock_bpm.max(40),
                state.global.input_level_db,
                eids,
                params,
                (state.selected_block as usize).min(11),
                0xFF,
            )[0]
        } else {
            match target_id {
                0 => {
                    let vol = state.global.output_vol.min(100);
                    let mut vb = [b' '; 10];
                    let vn = fmt_u16_trimmed(vol as u16, b"%", &mut vb);
                    QuickKnobView::new(b"P-VOL", &vb[..vn], vol, false)
                }
                1 => {
                    let b = state.clock_bpm.clamp(40, 240);
                    let mut bb = [b' '; 10];
                    let bn = fmt_u16_trimmed(b, b"", &mut bb);
                    QuickKnobView::new(b"BPM", &bb[..bn], (((b - 40) as u32) * 100 / 200) as u8, false)
                }
                3 => {
                    let mut db = [b' '; 10];
                    let dn = fmt_i8_db_trimmed(state.global.input_level_db.clamp(-20, 20), &mut db);
                    QuickKnobView::new(b"In dB", &db[..dn], 50, false)
                }
                _ => QuickKnobView::new(b"PARAM", b"--", 0, false),
            }
        }
    };

    // Compute per-widget dynamic state hashes and dirty mask (with Z-order overlap propagation).
    let mut new_hashes = [0u32; crate::CUSTOM_LCD_MAX_WIDGETS];
    let mut dirty_mask: u16 = 0;
    let mut vis_mask: u16 = 0;
    let mut stomp_hash_opt: Option<u16> = None;
    let mut drawn_rotary_cap = 0usize;
    let mut rects = [(0u16, 0u16, 0u16, 0u16); crate::CUSTOM_LCD_MAX_WIDGETS];
    for &raw_idx in &order_idx[..count] {
        let idx = raw_idx as usize;
        let w = &layout.widgets[idx];
        if !w.is_visible() || !w.visible_on_page(active_page) || w.x >= LCD_WIDTH || w.y >= LCD_HEIGHT {
            continue;
        }
        let rw = w.w.min(LCD_WIDTH - w.x);
        let rh = w.h.min(LCD_HEIGHT - w.y);
        if rw == 0 || rh == 0 {
            continue;
        }
        let Some(kind) = crate::LcdWidgetKind::from_u8(w.kind) else {
            continue;
        };
        if kind == crate::LcdWidgetKind::RotaryKnob {
            if drawn_rotary_cap >= crate::CUSTOM_LCD_MAX_ROTARY_KNOBS {
                continue;
            }
            drawn_rotary_cap += 1;
        }
        vis_mask |= 1 << idx;
        rects[idx] = widget_effective_rect(w, kind);

        let mut h: u32 = 0x811C_9DC5;
        fnv_u8(&mut h, w.kind);
        match kind {
            crate::LcdWidgetKind::TopMeter => {
                fnv_u8(&mut h, state.input_meter_level.min(100));
                fnv_u8(&mut h, u8::from(state.input_meter_clip));
                fnv_u8(&mut h, state.meter_level.min(100));
                fnv_u8(&mut h, u8::from(state.meter_clip));
            }
            crate::LcdWidgetKind::BodyMeter => {
                fnv_u8(&mut h, state.meter_level.min(100));
                fnv_u8(&mut h, u8::from(state.meter_clip));
            }
            crate::LcdWidgetKind::PresetTitle => {
                fnv_bytes(&mut h, &state.slot.to_le_bytes());
                fnv_u8(&mut h, u8::from(state.preset_dirty));
                fnv_bytes(&mut h, preset_name);
            }
            crate::LcdWidgetKind::StatusIcons => {
                fnv_u8(&mut h, u8::from(state.bt_active));
                fnv_u8(&mut h, u8::from(state.usb_configured));
                fnv_u8(&mut h, state.cpu_pct.min(100));
                fnv_u8(&mut h, state.dsp_warn);
                fnv_u8(&mut h, state.battery_pct.min(100));
            }
            crate::LcdWidgetKind::ScenePills => {
                fnv_u8(&mut h, state.active_scene.min(3));
            }
            crate::LcdWidgetKind::SignalChain => {
                fnv_u8(&mut h, state.selected_block);
                fnv_bytes(&mut h, &state.active_mask.to_le_bytes());
                fnv_bytes(&mut h, &state.empty_mask.to_le_bytes());
                fnv_bytes(&mut h, state.order);
                fnv_bytes(&mut h, state.block_categories);
            }
            crate::LcdWidgetKind::StompTiles => {
                let sh = *stomp_hash_opt.get_or_insert_with(|| stomp_cfg_digest(state.midi_cfg));
                fnv_bytes(&mut h, &state.stomp_active_mask.to_le_bytes());
                fnv_bytes(&mut h, &sh.to_le_bytes());
            }
            crate::LcdWidgetKind::QuickKnobDock => {
                for q in &state.fssd_knobs {
                    hash_quick_knob_view(&mut h, q);
                }
            }
            crate::LcdWidgetKind::SingleParam | crate::LcdWidgetKind::RotaryKnob => {
                let kv = resolve_single(w.arg0);
                hash_quick_knob_view(&mut h, &kv);
            }
            crate::LcdWidgetKind::BpmBadge => {
                fnv_bytes(&mut h, &state.clock_bpm.to_le_bytes());
                fnv_u8(&mut h, u8::from(state.tap_tempo_active));
                fnv_u8(&mut h, u8::from(state.tap_blink_on));
            }
            crate::LcdWidgetKind::ExpVolBadge => {
                fnv_u8(&mut h, state.exp_pct.min(100));
            }
            crate::LcdWidgetKind::ActiveModel => {
                let sel = (state.selected_block as usize).min(11);
                fnv_u8(&mut h, state.selected_block);
                fnv_u8(&mut h, state.block_categories[sel]);
                fnv_bytes(&mut h, state.selected_model_label);
            }
            crate::LcdWidgetKind::TunerStrip => {
                fnv_u8(&mut h, state.tuner_midi_note);
                fnv_u8(&mut h, state.tuner_octave as u8);
                fnv_u8(&mut h, state.tuner_cents as u8);
            }
            crate::LcdWidgetKind::LooperMini => {
                fnv_u8(&mut h, state.looper.state as u8);
                fnv_bytes(&mut h, &(state.looper.pos_ms / 100).to_le_bytes());
                fnv_bytes(&mut h, &(state.looper.len_ms / 100).to_le_bytes());
            }
            crate::LcdWidgetKind::FooterHints
            | crate::LcdWidgetKind::CustomText
            | crate::LcdWidgetKind::ShapePrim => {
                fnv_u8(&mut h, 1);
            }
        }
        new_hashes[idx] = h;
        let is_dirty = match widget_cache.as_ref() {
            Some((hashes, valid)) => redraw_all || ((**valid >> idx) & 1) == 0 || hashes[idx] != h,
            None => true,
        };
        if is_dirty {
            dirty_mask |= 1 << idx;
        }
    }

    // Z-order overlap propagation: if a lower widget is dirty, also repaint any overlapping widget.
    if !redraw_all && dirty_mask != 0 {
        for pos_a in 0..count {
            let ia = order_idx[pos_a] as usize;
            if ((dirty_mask >> ia) & 1) == 0 {
                continue;
            }
            let (ax0, ay0, ax1, ay1) = rects[ia];
            for pos_b in (pos_a + 1)..count {
                let ib = order_idx[pos_b] as usize;
                if ((vis_mask >> ib) & 1) == 0 || ((dirty_mask >> ib) & 1) != 0 {
                    continue;
                }
                let (bx0, by0, bx1, by1) = rects[ib];
                if widget_rects_overlap(ax0, ay0, ax1, ay1, bx0, by0, bx1, by1) {
                    dirty_mask |= 1 << ib;
                }
            }
        }
    }

    if !redraw_all && dirty_mask == 0 {
        return;
    }

    unsafe {
        if redraw_all {
            lcd_draw_rect(sink, 0, 0, LCD_WIDTH, LCD_HEIGHT, bg);
        }
        for &raw_idx in &order_idx[..count] {
            let idx = raw_idx as usize;
            if ((vis_mask >> idx) & 1) == 0 || ((dirty_mask >> idx) & 1) == 0 {
                continue;
            }
            let w = &layout.widgets[idx];
            let x = w.x;
            let y = w.y;
            let rw = w.w.min(LCD_WIDTH - x);
            let rh = w.h.min(LCD_HEIGHT - y);
            let Some(kind) = crate::LcdWidgetKind::from_u8(w.kind) else {
                continue;
            };
            let col = custom_palette_color(w.color_idx(), accent);
            let fill_card = if w.has_fill() { CARD } else { bg };
            let border = w.has_border();
            let align = w.align();
            let font_ov = w.font_scale();
            let radius = w.radius();

            match kind {
                crate::LcdWidgetKind::TopMeter => {
                    let half = (rw / 2).saturating_sub(2);
                    lcd_draw_rect(sink, x, y, rw, rh, TROUGH);
                    let in_fill = ((state.input_meter_level.min(100) as u32) * (half as u32) / 100) as u16;
                    let out_fill = ((state.meter_level.min(100) as u32) * (half as u32) / 100) as u16;
                    let in_col = if state.input_meter_clip { RED } else if state.input_meter_level >= 78 { AMBER } else { GREEN };
                    let out_col = if state.meter_clip { RED } else if state.meter_level >= 78 { AMBER } else { col };
                    if in_fill > 0 {
                        lcd_draw_rect(sink, x + half - in_fill, y, in_fill, rh, in_col);
                    }
                    let mid = x + rw / 2;
                    lcd_draw_rect(sink, mid, y, 2.min(rw), rh, BORDER);
                    if out_fill > 0 {
                        lcd_draw_rect(sink, mid + 2, y, out_fill.min(LCD_WIDTH.saturating_sub(mid + 2)), rh, out_col);
                    }
                }
                crate::LcdWidgetKind::BodyMeter => {
                    lcd_draw_rect(sink, x, y, rw, rh, fill_card);
                    let badge_w = if rw >= 84 { 38u16 } else { 0u16 };
                    let track_w = rw.saturating_sub(badge_w + 8);
                    let track_h = rh.saturating_sub(6).clamp(3, 12);
                    let ty = y + (rh.saturating_sub(track_h)) / 2;
                    let g_w = (track_w * 70) / 100;
                    let a_w = (track_w * 20) / 100;
                    let r_w = track_w.saturating_sub(g_w + a_w);
                    let fill = ((state.meter_level.min(100) as u32) * (track_w as u32) / 100) as u16;
                    draw_h_bar(sink, x + 4, ty, g_w, track_h, fill.min(g_w), GREEN, TROUGH);
                    draw_h_bar(sink, x + 4 + g_w, ty, a_w, track_h, fill.saturating_sub(g_w).min(a_w), AMBER, TROUGH);
                    draw_h_bar(
                        sink,
                        x + 4 + g_w + a_w,
                        ty,
                        r_w,
                        track_h,
                        if state.meter_clip { r_w } else { fill.saturating_sub(g_w + a_w).min(r_w) },
                        RED,
                        TROUGH,
                    );
                    if badge_w > 0 && rh >= 12 {
                        let bx = x + rw - badge_w - 2;
                        let by = y + (rh.saturating_sub(11)) / 2;
                        if state.meter_clip {
                            lcd_draw_rect(sink, bx, by, 34, 11, RED);
                            lcd_draw_bytes(sink, bx + 5, by + 2, b"CLIP", WHITE, RED, 1);
                        } else {
                            lcd_draw_rect(sink, bx, by, 34, 11, fill_card);
                            lcd_draw_bytes(sink, bx + 5, by + 2, b"LIVE", MUTED, fill_card, 1);
                        }
                    }
                }
                crate::LcdWidgetKind::PresetTitle => {
                    lcd_draw_rect(sink, x, y, rw, rh, bg);
                    let mut pbuf = [b'P', b'0', b'0', b'1', b' '];
                    format_u16_pad(crate::normalize_preset_slot(state.slot), &mut pbuf[1..4], 3);
                    if state.preset_dirty {
                        pbuf[4] = b'*';
                    }
                    let mut scale = if font_ov > 0 { font_ov.min(3) } else { w.arg0.clamp(1, 3) };
                    let p_len = if state.preset_dirty { 5 } else { 4 };
                    let nm_len = preset_name.iter().rposition(|&c| c != b' ' && c != 0).map(|i| i + 1).unwrap_or(0).min(preset_name.len());
                    while scale > 1 && ((p_len + 1 + nm_len) as u16 * 6 * scale as u16) > rw {
                        scale -= 1;
                    }
                    let ch_h = 8 * scale as u16;
                    let ty = y + (rh.saturating_sub(ch_h)) / 2;
                    let total_w = ((p_len + 1 + nm_len) as u16 * 6 * scale as u16).min(rw);
                    let px = match align {
                        1 => x + (rw.saturating_sub(total_w)) / 2,
                        2 => x + rw.saturating_sub(total_w).saturating_sub(3),
                        _ => x + 3,
                    };
                    lcd_draw_bytes(sink, px, ty, &pbuf[..p_len], col, bg, scale);
                    let name_x = px + ((p_len + 1) as u16) * 6 * (scale as u16);
                    if name_x < x + rw && nm_len > 0 {
                        let max_chars = ((x + rw - name_x) / (6 * scale as u16)) as usize;
                        let show = nm_len.min(max_chars);
                        if show > 0 {
                            lcd_draw_bytes(sink, name_x, ty, &preset_name[..show], WHITE, bg, scale);
                        }
                    }
                }
                crate::LcdWidgetKind::StatusIcons => {
                    lcd_draw_rect(sink, x, y, rw, rh, fill_card);
                    let ty = y + (rh.saturating_sub(7)) / 2;
                    let mut cx = x + 4;
                    if cx + 14 <= x + rw {
                        lcd_draw_bytes(sink, cx, ty, b"BT", if state.bt_active { BLUE } else { BORDER }, fill_card, 1);
                        cx += 18;
                    }
                    if cx + 20 <= x + rw {
                        lcd_draw_bytes(sink, cx, ty, b"USB", if state.usb_configured { GREEN } else { MUTED }, fill_card, 1);
                        cx += 24;
                    }
                    if cx + 24 <= x + rw {
                        let bar_w = 20u16;
                        let fill = (((state.cpu_pct.min(100) as u16) * bar_w + 50) / 100).clamp(1, bar_w);
                        let cpu_col = if state.dsp_warn >= 2 || state.cpu_pct >= 88 { RED } else if state.dsp_warn == 1 || state.cpu_pct >= 70 { AMBER } else { GREEN };
                        draw_h_bar(sink, cx, ty + 1, bar_w, 5, fill, cpu_col, TROUGH);
                        cx += 26;
                    }
                    if cx + 24 <= x + rw {
                        let mut bbuf = *b"100%";
                        format_u16_pad(state.battery_pct.min(100) as u16, &mut bbuf[0..3], 3);
                        lcd_draw_bytes(sink, cx, ty, &bbuf, if state.battery_pct <= 20 { RED } else { GREEN }, fill_card, 1);
                    }
                }
                crate::LcdWidgetKind::ScenePills => {
                    lcd_draw_rect(sink, x, y, rw, rh, bg);
                    let gap = 3u16;
                    let pw = rw.saturating_sub(gap * 3) / 4;
                    let ph = rh.saturating_sub(2).max(10);
                    let sc_act = state.active_scene.min(3) as usize;
                    for s in 0..4usize {
                        let px = x + (s as u16) * (pw + gap);
                        let active = s == sc_act;
                        let pbg = if active { col } else { CARD };
                        let pfg = if active { bg } else { MUTED };
                        lcd_draw_rect(sink, px, y + 1, pw, ph, pbg);
                        if !active {
                            draw_box_outline(sink, px, y + 1, pw, ph, 1, BORDER);
                        }
                        let lbl = [b'S', b'1' + (s as u8)];
                        let lx = px + (pw.saturating_sub(12)) / 2;
                        let ly = y + 1 + (ph.saturating_sub(7)) / 2;
                        lcd_draw_bytes(sink, lx, ly, &lbl, pfg, pbg, 1);
                    }
                }
                crate::LcdWidgetKind::SignalChain => {
                    lcd_draw_rect(sink, x, y, rw, rh, bg);
                    let rows: u16 = if w.arg0 == 1 || (w.arg0 == 0 && rh >= 48) { 2 } else { 1 };
                    let cols: u16 = if rows == 2 { 6 } else { 12 };
                    let gap = 2u16;
                    let tw = rw.saturating_sub(gap * (cols + 1)) / cols;
                    let th = rh.saturating_sub(gap * (rows + 1)) / rows;
                    if tw >= 8 && th >= 10 {
                        let sel = (state.selected_block as usize).min(11);
                        for pos in 0..12usize {
                            let r = (pos as u16) / cols;
                            let c = (pos as u16) % cols;
                            let tx = x + gap + c * (tw + gap);
                            let ty = y + gap + r * (th + gap);
                            let slot = (state.order[pos] as usize).min(11);
                            let cat = (state.block_categories[slot] as usize).min(11);
                            let is_empty = ((state.empty_mask >> slot) & 1) != 0;
                            let on = !is_empty && ((state.active_mask >> slot) & 1) != 0;
                            let ccol = if is_empty { BORDER } else if on { CAT_COLORS[cat] } else { MUTED };
                            let tbg = if on { rgb565(26, 32, 42) } else { CARD };
                            lcd_draw_rect(sink, tx, ty, tw, th, tbg);
                            lcd_draw_rect(sink, tx, ty, tw, 2.min(th), ccol);
                            if slot == sel {
                                draw_box_outline(sink, tx, ty, tw, th, 1, WHITE);
                            }
                            if tw >= 20 && th >= 14 {
                                let tag = short_cat_tag(cat);
                                let lx = tx + (tw.saturating_sub(tag.len() as u16 * 6)) / 2;
                                let ly = ty + (th.saturating_sub(7)) / 2;
                                lcd_draw_bytes(sink, lx, ly, tag, if is_empty { BORDER } else { WHITE }, tbg, 1);
                            }
                        }
                    }
                }
                crate::LcdWidgetKind::StompTiles => {
                    lcd_draw_rect(sink, x, y, rw, rh, bg);
                    let rows = 2u16;
                    let cols = 4u16;
                    let gap = 3u16;
                    let tw = rw.saturating_sub(gap * (cols + 1)) / cols;
                    let th = rh.saturating_sub(gap * (rows + 1)) / rows;
                    if tw >= 16 && th >= 14 {
                        for i in 0..8usize {
                            let r = (i as u16) / cols;
                            let c = (i as u16) % cols;
                            let tx = x + gap + c * (tw + gap);
                            let ty = y + gap + r * (th + gap);
                            let st = &state.midi_cfg.stomps[i];
                            let tgt = &st.targets[0];
                            let active = ((state.stomp_active_mask >> i) & 1) != 0;
                            let bar = if active { col } else if st.enabled { MUTED } else { BORDER };
                            let tbg = if active { rgb565(26, 36, 48) } else { CARD };
                            lcd_draw_rect(sink, tx, ty, tw, th, tbg);
                            lcd_draw_rect(sink, tx, ty, tw, 3.min(th), bar);
                            let mut lbl = [b'F', b'S', b'1' + (i as u8)];
                            let slice: &[u8] = if st.enabled && tgt.kind == 1 {
                                let sl = (tgt.slot as usize).min(11);
                                short_cat_tag((state.block_categories[sl] as usize).min(11))
                            } else if st.enabled && tgt.kind == 5 {
                                lbl[0] = b'S';
                                lbl[1] = b'C';
                                lbl[2] = b'1' + (tgt.param.min(3));
                                &lbl[..3]
                            } else if st.enabled && tgt.kind == 2 {
                                b"GRP"
                            } else {
                                &lbl[..3]
                            };
                            let lx = tx + (tw.saturating_sub(slice.len() as u16 * 6)) / 2;
                            let ly = ty + (th.saturating_sub(7)) / 2 + 1;
                            lcd_draw_bytes(sink, lx, ly, slice, if active { WHITE } else { MUTED }, tbg, 1);
                        }
                    }
                }
                crate::LcdWidgetKind::QuickKnobDock => {
                    lcd_draw_rect(sink, x, y, rw, rh, fill_card);
                    lcd_draw_rect(sink, x, y, rw, 1, BORDER);
                    let cw = rw / 3;
                    for k in 0..3usize {
                        let kx = x + (k as u16) * cw;
                        let col_w = if k == 2 { rw - cw * 2 } else { cw };
                        let q = &state.fssd_knobs[k];
                        let ll = (q.label_len as usize).min(12);
                        let vl = (q.value_len as usize).min(10);
                        let fill_col = UI_MATTE_ACCENT;
                        if w.arg0 == 2 && rh >= 68 && col_w >= 76 {
                            draw_rotary_knob(
                                sink,
                                kx + col_w / 2,
                                y + rh / 2,
                                &q.label[..ll],
                                &q.value[..vl],
                                q.pct,
                                fill_col,
                                true,
                                fill_card,
                            );
                            continue;
                        }
                        if k > 0 {
                            lcd_draw_rect(sink, kx, y + 4, 1, rh.saturating_sub(8), BORDER);
                        }
                        if ll > 0 && rh >= 16 {
                            let lw = (ll as u16) * 6;
                            let lx = kx + (col_w.saturating_sub(lw)) / 2;
                            lcd_draw_bytes(sink, lx, y + 4, &q.label[..ll], MUTED, fill_card, 1);
                        }
                        if w.arg0 == 0 && rh >= 28 {
                            let bw = col_w.saturating_sub(14).max(8);
                            let bx = kx + (col_w.saturating_sub(bw)) / 2;
                            let by = y + (rh * 36) / 100;
                            let bh = (rh / 6).clamp(4, 10);
                            draw_h_bar(
                                sink,
                                bx,
                                by,
                                bw,
                                bh,
                                (((q.pct.min(100) as u32) * (bw as u32) + 50) / 100) as u16,
                                fill_col,
                                TROUGH,
                            );
                        }
                        if vl > 0 {
                            let sc: u8 = if rh >= 44 && vl <= 6 && col_w >= (vl as u16 * 12 + 4) { 2 } else { 1 };
                            let vw = (vl as u16) * 6 * (sc as u16);
                            let vx = kx + (col_w.saturating_sub(vw)) / 2;
                            let vy = y + rh.saturating_sub(sc as u16 * 8 + 4);
                            lcd_draw_bytes(sink, vx, vy, &q.value[..vl], WHITE, fill_card, sc);
                        }
                    }
                }
                crate::LcdWidgetKind::SingleParam => {
                    lcd_draw_rect(sink, x, y, rw, rh, fill_card);
                    let kv = resolve_single(w.arg0);
                    let ll = (kv.label_len as usize).min(12);
                    let vl = (kv.value_len as usize).min(10);
                    if ll > 0 && rh >= 16 {
                        lcd_draw_bytes(sink, x + 5, y + 3, &kv.label[..ll], MUTED, fill_card, 1);
                    }
                    let has_bar = rh >= 34;
                    if has_bar {
                        let bw = rw.saturating_sub(10).max(6);
                        let fill = (((kv.pct.min(100) as u32) * (bw as u32) + 50) / 100) as u16;
                        draw_h_bar(sink, x + 5, y + 12, bw, 5, fill, col, TROUGH);
                    }
                    if vl > 0 {
                        let sc: u8 = if font_ov > 0 {
                            font_ov.min(2)
                        } else if rh >= 38 && vl <= 6 && rw >= (vl as u16 * 12 + 10) {
                            2
                        } else {
                            1
                        };
                        let mut vy = y + rh.saturating_sub(sc as u16 * 8 + 3);
                        if has_bar {
                            vy = vy.max(y + 21);
                        }
                        lcd_draw_bytes(sink, x + 5, vy, &kv.value[..vl], WHITE, fill_card, sc);
                    }
                }
                crate::LcdWidgetKind::BpmBadge => {
                    let bbg = if state.tap_tempo_active && state.tap_blink_on { AMBER } else { fill_card };
                    let bfg = if state.tap_tempo_active && state.tap_blink_on { bg } else { col };
                    lcd_draw_rect(sink, x, y, rw, rh, bbg);
                    let mut buf = *b"BPM ---";
                    if state.clock_bpm >= 40 {
                        format_u16_pad(state.clock_bpm.min(999), &mut buf[4..7], 3);
                    }
                    let sc: u8 = if font_ov > 0 { font_ov.min(2) } else if rh >= 22 && rw >= 88 { 2 } else { 1 };
                    let lx = x + (rw.saturating_sub(7 * 6 * sc as u16)) / 2;
                    let ly = y + (rh.saturating_sub(8 * sc as u16)) / 2;
                    lcd_draw_bytes(sink, lx, ly, &buf, bfg, bbg, sc);
                }
                crate::LcdWidgetKind::ExpVolBadge => {
                    lcd_draw_rect(sink, x, y, rw, rh, fill_card);
                    let mut buf = *b"EXP 000%";
                    format_u16_pad(state.exp_pct.min(100) as u16, &mut buf[4..7], 3);
                    let ty = y + 3;
                    if rh >= 12 {
                        lcd_draw_bytes(sink, x + 4, ty, &buf, col, fill_card, 1);
                    }
                    if rh >= 18 {
                        let bw = rw.saturating_sub(8).max(4);
                        let fill = (((state.exp_pct.min(100) as u16) * bw + 50) / 100).min(bw);
                        draw_h_bar(sink, x + 4, y + rh - 7, bw, 4, fill, col, TROUGH);
                    }
                }
                crate::LcdWidgetKind::ActiveModel => {
                    lcd_draw_rect(sink, x, y, rw, rh, fill_card);
                    let sel = (state.selected_block as usize).min(11);
                    let cat = (state.block_categories[sel] as usize).min(11);
                    let tag = short_cat_tag(cat);
                    let mlen = state.selected_model_label
                        .iter()
                        .rposition(|&c| c != 0 && c != b' ')
                        .map(|i| i + 1)
                        .unwrap_or(0);
                    if rw <= 96 && rh >= 64 {
                        // Tall narrow card (e.g. Compact 3-Knob left AMP card): stack pill + icon + 1-2 line model name.
                        let pill_w = measure_aa_text_width(tag, 1) + 8;
                        let px = x + (rw.saturating_sub(pill_w)) / 2;
                        lcd_draw_rect(sink, px, y + 6, pill_w, 13, CAT_COLORS[cat]);
                        lcd_draw_bytes(sink, px + 4, y + 7, tag, bg, CAT_COLORS[cat], 1);
                        let icon_idx = cat.min(STOMP_FX_ICONS.len().saturating_sub(1));
                        let ix = x + (rw.saturating_sub(11)) / 2;
                        draw_stomp_fx_icon(sink, ix, y + 26, icon_idx, CAT_COLORS[cat]);
                        let max_c = ((rw.saturating_sub(8)) / 6).max(1) as usize;
                        let name_slice = &state.selected_model_label[..mlen];
                        let (l1, l2): (&[u8], &[u8]) = if measure_aa_text_width(name_slice, 1) <= rw.saturating_sub(6) {
                            (name_slice, &[])
                        } else if let Some(sp) = name_slice[..name_slice.len().min(max_c)].iter().rposition(|&b| b == b' ') {
                            let rest = &name_slice[sp + 1..];
                            (&name_slice[..sp], &rest[..rest.len().min(max_c)])
                        } else {
                            let s1 = name_slice.len().min(max_c);
                            let rest = &name_slice[s1..];
                            (&name_slice[..s1], &rest[..rest.len().min(max_c)])
                        };
                        let y1 = if l2.is_empty() { y + 48 } else { y + 44 };
                        if !l1.is_empty() {
                            let x1 = x + (rw.saturating_sub(measure_aa_text_width(l1, 1))) / 2;
                            lcd_draw_bytes(sink, x1, y1, l1, WHITE, fill_card, 1);
                        }
                        if !l2.is_empty() {
                            let x2 = x + (rw.saturating_sub(measure_aa_text_width(l2, 1))) / 2;
                            lcd_draw_bytes(sink, x2, y1 + 12, l2, MUTED, fill_card, 1);
                        }
                    } else {
                        let tw = measure_aa_text_width(tag, 1);
                        let ty = y + (rh.saturating_sub(11)) / 2;
                        lcd_draw_rect(sink, x + 3, ty, tw + 6, 11, CAT_COLORS[cat]);
                        lcd_draw_bytes(sink, x + 6, ty, tag, bg, CAT_COLORS[cat], 1);
                        let mx = x + tw + 13;
                        if mx < x + rw {
                            let avail_w = x + rw - mx;
                            let mut show = mlen;
                            while show > 0 && measure_aa_text_width(&state.selected_model_label[..show], 1) > avail_w {
                                show -= 1;
                            }
                            if show > 0 {
                                lcd_draw_bytes(sink, mx, ty, &state.selected_model_label[..show], WHITE, fill_card, 1);
                            }
                        }
                    }
                }
                crate::LcdWidgetKind::FooterHints => {
                    lcd_draw_rect(sink, x, y, rw, rh, fill_card);
                    let txt = b"PARA:Preset  K1-3:Knob  EDIT:FX";
                    let mut show = txt.len();
                    while show > 0 && measure_aa_text_width(&txt[..show], 1) > rw.saturating_sub(4) {
                        show -= 1;
                    }
                    if show > 0 {
                        let lx = x + (rw.saturating_sub(measure_aa_text_width(&txt[..show], 1))) / 2;
                        let ly = y + (rh.saturating_sub(11)) / 2;
                        lcd_draw_bytes(sink, lx, ly, &txt[..show], MUTED, fill_card, 1);
                    }
                }
                crate::LcdWidgetKind::TunerStrip => {
                    lcd_draw_rect(sink, x, y, rw, rh, fill_card);
                    let note = NOTE_NAMES[(state.tuner_midi_note as usize) % 12];
                    let oct = (state.tuner_octave.clamp(-1, 9) + b'0' as i8) as u8;
                    let mut nbuf = [note[0], note[1], oct];
                    if nbuf[1] == b' ' {
                        nbuf[1] = oct;
                        nbuf[2] = b' ';
                    }
                    let in_tune = state.tuner_cents.abs() <= 4;
                    let ncol = if in_tune { GREEN } else { AMBER };
                    let ty = y + (rh.saturating_sub(7)) / 2;
                    lcd_draw_bytes(sink, x + 4, ty, &nbuf, ncol, fill_card, 1);
                    let bx = x + 28;
                    if bx + 16 < x + rw {
                        let bw = (x + rw).saturating_sub(bx + 4);
                        let by = y + (rh.saturating_sub(5)) / 2;
                        lcd_draw_rect(sink, bx, by, bw, 5, TROUGH);
                        let mid = bx + bw / 2;
                        lcd_draw_rect(sink, mid, by.saturating_sub(1), 1, 7, WHITE);
                        let off = ((state.tuner_cents.clamp(-50, 50) as i32) * (bw as i32 / 2)) / 50;
                        let px = (mid as i32 + off).clamp(bx as i32, (bx + bw.saturating_sub(3)) as i32) as u16;
                        lcd_draw_rect(sink, px, by, 3, 5, ncol);
                    }
                }
                crate::LcdWidgetKind::CustomText => {
                    lcd_draw_rect(sink, x, y, rw, rh, if w.has_fill() { CARD } else { bg });
                    let tbg = if w.has_fill() { CARD } else { bg };
                    let blen = layout.custom_banner.iter().rposition(|&c| c != 0 && c != b' ').map(|i| i + 1).unwrap_or(0);
                    let slice = if blen > 0 { &layout.custom_banner[..blen] } else { b"OPENGP150" };
                    let mut sc = if font_ov > 0 { font_ov.min(3) } else { w.arg0.clamp(1, 2) };
                    while sc > 1 && measure_aa_text_width(&slice[..slice.len()], sc) > rw {
                        sc -= 1;
                    }
                    let mut show = slice.len();
                    while show > 0 && measure_aa_text_width(&slice[..show], sc) > rw {
                        show -= 1;
                    }
                    if show > 0 {
                        let tw = measure_aa_text_width(&slice[..show], sc);
                        let lx = match align {
                            0 => x + 3,
                            2 => x + rw.saturating_sub(tw).saturating_sub(3),
                            _ => x + (rw.saturating_sub(tw)) / 2,
                        };
                        let lh = aa_font_for_scale(sc).line_height as u16;
                        let ly = y + (rh.saturating_sub(lh)) / 2;
                        lcd_draw_bytes(sink, lx, ly, &slice[..show], col, tbg, sc);
                    }
                }
                crate::LcdWidgetKind::RotaryKnob => {
                    let kv = resolve_single(w.arg0);
                    let ll = (kv.label_len as usize).min(12);
                    let vl = (kv.value_len as usize).min(10);
                    let cx = (x + rw / 2).clamp(38, LCD_WIDTH - 38);
                    let cy = (y + rh / 2).clamp(40, LCD_HEIGHT - 44);
                    draw_rotary_knob(
                        sink,
                        cx,
                        cy,
                        &kv.label[..ll],
                        &kv.value[..vl],
                        kv.pct,
                        UI_MATTE_ACCENT,
                        border,
                        bg,
                    );
                }
                crate::LcdWidgetKind::LooperMini => {
                    lcd_draw_rect(sink, x, y, rw, rh, fill_card);
                    let (st_txt, st_col): (&[u8], u16) = match state.looper.state {
                        crate::looper::LooperState::Recording => (b"REC ", RED),
                        crate::looper::LooperState::Overdubbing => (b"DUB ", AMBER),
                        crate::looper::LooperState::Playing => (b"PLAY", GREEN),
                        crate::looper::LooperState::Stopped => (b"STOP", MUTED),
                        crate::looper::LooperState::Empty => (b"LOOP", MUTED),
                    };
                    let ty = y + 4;
                    lcd_draw_bytes(sink, x + 5, ty, st_txt, st_col, fill_card, 1);
                    if rh >= 18 && rw >= 30 {
                        let bw = rw.saturating_sub(10).max(8);
                        let fill = if state.looper.len_ms > 0 {
                            (((state.looper.pos_ms.min(state.looper.len_ms) as u64) * (bw as u64))
                                / (state.looper.len_ms as u64)) as u16
                        } else {
                            0
                        };
                        draw_h_bar(sink, x + 5, y + rh - 8, bw, 4, fill.min(bw), st_col, TROUGH);
                    }
                }
                crate::LcdWidgetKind::ShapePrim => {
                    match w.arg0 {
                        1 => {
                            // Crisp divider line (horizontal if rw >= rh, else vertical)
                            if rw >= rh {
                                lcd_draw_rect(sink, x, y + rh / 2, rw, 1, col);
                            } else {
                                lcd_draw_rect(sink, x + rw / 2, y, 1, rh, col);
                            }
                        }
                        2 => {
                            // Native 11x11 FX icon centered in widget
                            let icon = (w.color_idx() as usize) % STOMP_FX_ICONS.len();
                            let ix = x + (rw.saturating_sub(11)) / 2;
                            let iy = y + (rh.saturating_sub(11)) / 2;
                            draw_stomp_fx_icon(sink, ix, iy, icon, col);
                        }
                        _ => {
                            if w.has_fill() {
                                lcd_draw_rect(sink, x, y, rw, rh, col);
                            } else {
                                lcd_draw_rect(sink, x, y, rw, rh, CARD);
                            }
                        }
                    }
                }
            }
            if border && !matches!(kind, crate::LcdWidgetKind::RotaryKnob) {
                draw_box_outline(sink, x, y, rw, rh, 1, col);
                if radius > 0 && rw >= 4 && rh >= 4 {
                    // 1px corner soften for rounded-feel border
                    lcd_draw_rect(sink, x, y, 1, 1, bg);
                    lcd_draw_rect(sink, x + rw - 1, y, 1, 1, bg);
                    lcd_draw_rect(sink, x, y + rh - 1, 1, 1, bg);
                    lcd_draw_rect(sink, x + rw - 1, y + rh - 1, 1, 1, bg);
                }
            }
            if let Some((hashes, valid)) = widget_cache.as_mut() {
                hashes[idx] = new_hashes[idx];
                **valid |= 1 << idx;
            }
        }
    }
}
