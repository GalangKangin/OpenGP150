// SPDX-License-Identifier: GPL-3.0-only
// OpenGP150 — 1:1 Desktop GP-150 Hardware Emulator (`--emulator`, `--headless-screenshot`, `--emu-snapshot`).
// Runs the exact `opengp150_core::lcd_ui` 320x240 RGB565 firmware renderer, `FootswitchCtrl`
// gesture state machine, and `ExpMenuDraft` staging backed by a real `FwNode` DSP/MIDI/Preset engine.

use std::fs::{self, File};
use std::io::Write;
use std::path::PathBuf;
use std::time::Instant;

use eframe::egui;
use opengp150_core::fs_ctrl::{
    FS_BIT_A, FS_BIT_B, FootswitchCtrl, FsAction, FsContext, MODE_TOAST_MS,
};
use opengp150_core::fw_node::{ExpMenuDraft, FwNode};
use opengp150_core::lcd_ui::{
    DRUM_MENU_ITEMS, EXP_MENU_ITEMS, GLOBAL_CATEGORY_COUNT, GLOBAL_EQ_MENU_ITEMS,
    HELP_GUIDE_PAGES, LCD_HEIGHT, LCD_WIDTH, LcdNavState, LcdSink, LcdUiState,
    QUICK_KNOB_MENU_ITEMS, QuickKnobTarget, QuickKnobView, UiPage, UiRenderCache,
    build_custom_quick_knobs, global_category_items, global_subpage_item_idx, render_ui_frame,
    resolve_quick_knob_target, step_valid_quick_knob_target,
};
use opengp150_core::looper::{LOOPER_MAX_SAMPLES, LooperState};
use opengp150_core::midi::{MidiMessage, MidiTransport};
use opengp150_core::{
    BLOCK_COUNT, SetlistBank, crc32_ieee, effect_category_from_id, effect_param_descs,
    is_amp_mix_effect,
};

const SAVE_CHARSET: &[u8] =
    b" ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_+/!.";

fn step_save_char(cur: u8, delta: i8) -> u8 {
    let pos = SAVE_CHARSET.iter().position(|&c| c == cur).unwrap_or(0) as i32;
    let next = (pos + delta as i32).rem_euclid(SAVE_CHARSET.len() as i32) as usize;
    SAVE_CHARSET[next]
}

fn copy_preset_name_for_edit(src: &[u8]) -> [u8; 16] {
    let mut out = [b' '; 16];
    for i in 0..16.min(src.len()) {
        let c = src[i];
        if c == 0 {
            break;
        }
        out[i] = if SAVE_CHARSET.contains(&c) { c } else { b' ' };
    }
    out
}

fn commit_edited_preset_name(src: &[u8; 16], dst: &mut [u8]) {
    let trimmed_len = src.iter().rposition(|&c| c != b' ').map(|i| i + 1).unwrap_or(0);
    dst[..16].fill(0);
    if trimmed_len == 0 {
        dst[..16].copy_from_slice(b"OpenGP150 Preset");
    } else {
        dst[..trimmed_len].copy_from_slice(&src[..trimmed_len]);
    }
}

fn peak_to_meter_pct(peak: f32) -> u8 {
    if !peak.is_finite() || peak <= 0.003 {
        0
    } else if peak < 0.05 {
        ((peak - 0.003) * (30.0 / 0.047)) as u8
    } else if peak < 0.25 {
        (30.0 + (peak - 0.05) * (35.0 / 0.20)) as u8
    } else if peak < 0.71 {
        (65.0 + (peak - 0.25) * (23.0 / 0.46)) as u8
    } else {
        (88.0 + ((peak - 0.71) / 0.285).clamp(0.0, 1.0) * 12.0) as u8
    }
}

fn step_selected_in_order(order: &[u8; BLOCK_COUNT], selected: u8, delta: i8) -> u8 {
    let sel = (selected as usize).min(BLOCK_COUNT - 1) as u8;
    let cur_pos = order
        .iter()
        .position(|&s| (s as usize).min(BLOCK_COUNT - 1) as u8 == sel)
        .unwrap_or(0);
    let next_pos = ((cur_pos as i16 + delta as i16).rem_euclid(BLOCK_COUNT as i16)) as usize;
    (order[next_pos] as usize).min(BLOCK_COUNT - 1) as u8
}

fn move_slot_in_order(node: &mut FwNode, slot_idx: usize, delta: i8) {
    if delta == 0 {
        return;
    }
    let target = slot_idx.min(BLOCK_COUNT - 1) as u8;
    let Some(mut pos) = node
        .dsp
        .order
        .iter()
        .position(|&s| (s as usize).min(BLOCK_COUNT - 1) as u8 == target)
    else {
        return;
    };
    let dest = (pos as i16 + delta as i16).clamp(0, (BLOCK_COUNT - 1) as i16) as usize;
    while pos < dest {
        node.dsp.order.swap(pos, pos + 1);
        pos += 1;
    }
    while pos > dest {
        node.dsp.order.swap(pos, pos - 1);
        pos -= 1;
    }
    node.active_preset[0x78..0x84].copy_from_slice(&node.dsp.order);
}

fn adjust_block_param(node: &mut FwNode, block_idx: usize, row_idx: usize, delta: i8) {
    let slot = block_idx.min(BLOCK_COUNT - 1);
    let eid = node.dsp.slots[slot].effect_id;
    let cat = effect_category_from_id(eid, slot);
    let descs = effect_param_descs(eid, slot);
    let Some(desc) = descs.get(row_idx) else {
        return;
    };
    let ir_val = node.dsp.slots[slot].params[opengp150_core::CAB_IR_SLOT_PARAM_IDX];
    let nam_pwr_val = node.dsp.slots[slot].params[opengp150_core::NAM_PWR_AMP_PARAM_IDX];
    if opengp150_core::is_cab_param_disabled_for_ir(cat, desc.param_idx, ir_val)
        || opengp150_core::is_nam_power_param_disabled(cat, desc.param_idx, nam_pwr_val)
    {
        return;
    }
    let is_model = desc.unit == opengp150_core::ParamUnit::ModelIndex
        || desc.param_idx as usize >= opengp150_core::MAX_SLOT_PARAMS;
    let p_idx = if is_model {
        opengp150_core::MODEL_SELECT_PARAM_IDX
    } else {
        (desc.param_idx as usize).min(opengp150_core::MAX_SLOT_PARAMS - 1)
    };
    let cur = if is_model {
        opengp150_core::effect_model_from_id(eid, slot) as f32
    } else {
        node.dsp.slots[slot].params[p_idx]
    };
    let next = opengp150_core::step_param_value_with_mode(
        desc,
        cur,
        delta,
        node.global.fine_param_step,
    );
    node.set_slot_param(slot, desc.param_idx as usize, next);
}

fn adjust_global_item(node: &mut FwNode, item_idx: usize, delta: i8) -> bool {
    if delta == 0 {
        return false;
    }
    let d = delta as i32;
    let g = &mut node.global;
    match item_idx {
        0 => g.input_level_db = (g.input_level_db as i32 + d).clamp(-20, 20) as i8,
        1 => g.output_vol = (g.output_vol as i32 + d).clamp(0, 100) as u8,
        2 => {
            g.no_cab_left = !g.no_cab_left;
            node.dsp.no_cab_left = g.no_cab_left;
        }
        3 => {
            g.no_cab_right = !g.no_cab_right;
            node.dsp.no_cab_right = g.no_cab_right;
        }
        4 => g.usb_mode = (g.usb_mode as i32 + d).rem_euclid(4) as u8,
        5 => g.usb_audio_vol = (g.usb_audio_vol as i32 + d).clamp(0, 100) as u8,
        6 => g.usb_rec_vol = (g.usb_rec_vol as i32 + d).clamp(0, 100) as u8,
        8 => g.bt_vol = (g.bt_vol as i32 + d).clamp(0, 100) as u8,
        9 => g.midi_channel = (g.midi_channel as i32 + d).rem_euclid(17) as u8,
        10 => g.midi_in_source = (g.midi_in_source as i32 + d).rem_euclid(4) as u8,
        11 => g.midi_cc_profile = u8::from(g.midi_cc_profile == 0),
        12 => g.eq_enabled = !g.eq_enabled,
        14 => {
            g.hp_mode = u8::from(g.hp_mode == 0);
            if g.hp_mode == 0 {
                g.trrs_mic_enabled = false;
            }
        }
        15 => g.usb_charge = (g.usb_charge as i32 + d).rem_euclid(3) as u8,
        16 => g.cpu_mode = (g.cpu_mode as i32 + d).rem_euclid(6) as u8,
        17 => g.lcd_brightness = (g.lcd_brightness as i32 + d * 5).clamp(10, 100) as u8,
        18 => g.footswitch_mode = (g.footswitch_mode as i32 + d).rem_euclid(5) as u8,
        19 => g.midi_tx_feedback = !g.midi_tx_feedback,
        20 => g.midi_clock_sync = !g.midi_clock_sync,
        21 => g.auto_save_preset = !g.auto_save_preset,
        22 => g.fine_param_step = !g.fine_param_step,
        23 => g.main_out_mode = (g.main_out_mode as i32 + d).rem_euclid(3) as u8,
        29 => {
            g.trrs_mic_enabled = !g.trrs_mic_enabled;
            if g.trrs_mic_enabled {
                g.hp_mode = 1;
            }
        }
        30 => {
            let step = if g.fine_param_step { 1 } else { 5 };
            g.trrs_mic_vol = (g.trrs_mic_vol as i32 + d * step).clamp(0, 100) as u8;
        }
        31 => g.trrs_mic_route = (g.trrs_mic_route as i32 + d).rem_euclid(3) as u8,
        32 => {
            // Visual order: Simplified (1) -> Original (0) -> Custom (2); numeric IDs unchanged.
            const ORDER: [u8; 3] = [
                opengp150_core::STARTUP_VIEW_SIMPLIFIED,
                opengp150_core::STARTUP_VIEW_RIG_VIEW,
                opengp150_core::STARTUP_VIEW_CUSTOM,
            ];
            let pos = ORDER.iter().position(|&v| v == g.startup_view).unwrap_or(0);
            g.startup_view = ORDER[(pos as i32 + d).rem_euclid(3) as usize];
        }
        34 => {
            g.fs_ab_hold_mode = u8::from(g.fs_ab_hold_mode == 0);
        }
        35..=39 => {
            let bit = 1u8 << (item_idx - 35);
            let next = g.enabled_fs_modes ^ bit;
            if (next & 0x1F) != 0 {
                g.enabled_fs_modes = next & 0x1F;
            }
        }
        40 => {
            g.hybrid_layout = (g.hybrid_layout as i32 + d).rem_euclid(3) as u8;
        }
        41 => {
            g.adc_input_mode = (g.adc_input_mode as i32 + d).rem_euclid(3) as u8;
        }
        _ => return false,
    }
    true
}

fn adjust_global_eq_item(node: &mut FwNode, item_idx: usize, delta: i8) -> bool {
    if delta == 0 {
        return false;
    }
    let d = delta as i32;
    let g = &mut node.global;
    let step_freq = |cur: u16| -> u16 {
        let step = ((cur as i32) / 14).max(2);
        (cur as i32 + d * step).clamp(20, 20000) as u16
    };
    match item_idx {
        0 => g.eq_enabled = !g.eq_enabled,
        1 => g.eq_post = !g.eq_post,
        2 => {
            let c = g.eq_low_cut_hz as i32;
            let n = if c == 0 {
                if d > 0 { 80 } else { 0 }
            } else {
                c + d * 10
            };
            g.eq_low_cut_hz = if n < 20 { 0 } else { n.clamp(20, 500) as u16 };
        }
        3 => {
            let c = g.eq_high_cut_hz as i32;
            let n = if c == 0 {
                if d < 0 { 12000 } else { 2000 }
            } else {
                c + d * 500
            };
            g.eq_high_cut_hz = if !(2000..=20000).contains(&n) {
                0
            } else {
                n as u16
            };
        }
        4 => g.eq_band_types ^= 1,
        5 => g.eq_bands[0].freq_hz = step_freq(g.eq_bands[0].freq_hz),
        6 => g.eq_bands[0].gain_db10 = (g.eq_bands[0].gain_db10 as i32 + d).clamp(-120, 120) as i16,
        7 => g.eq_bands[0].q_x10 = (g.eq_bands[0].q_x10 as i32 + d).clamp(3, 100) as u8,
        8 => g.eq_bands[1].freq_hz = step_freq(g.eq_bands[1].freq_hz),
        9 => g.eq_bands[1].gain_db10 = (g.eq_bands[1].gain_db10 as i32 + d).clamp(-120, 120) as i16,
        10 => g.eq_bands[1].q_x10 = (g.eq_bands[1].q_x10 as i32 + d).clamp(3, 100) as u8,
        11 => g.eq_bands[2].freq_hz = step_freq(g.eq_bands[2].freq_hz),
        12 => g.eq_bands[2].gain_db10 = (g.eq_bands[2].gain_db10 as i32 + d).clamp(-120, 120) as i16,
        13 => g.eq_bands[2].q_x10 = (g.eq_bands[2].q_x10 as i32 + d).clamp(3, 100) as u8,
        14 => g.eq_band_types ^= 2,
        15 => g.eq_bands[3].freq_hz = step_freq(g.eq_bands[3].freq_hz),
        16 => g.eq_bands[3].gain_db10 = (g.eq_bands[3].gain_db10 as i32 + d).clamp(-120, 120) as i16,
        17 => g.eq_bands[3].q_x10 = (g.eq_bands[3].q_x10 as i32 + d).clamp(3, 100) as u8,
        _ => return false,
    }
    true
}

fn page_for_fs_mode(mode: u8) -> UiPage {
    match mode {
        1 => UiPage::StompGig,
        4 => UiPage::SetlistDeck,
        _ => UiPage::Home,
    }
}

fn build_selected_model_label(node: &FwNode, sel: usize) -> [u8; 24] {
    let sel_eid = node.dsp.slots[sel].effect_id;
    let sel_c = effect_category_from_id(sel_eid, sel);
    let mut model_lbl = [0u8; 24];
    if !opengp150_core::is_effect_empty(sel_eid) {
        let src_str: &str = if let Some(ufx_slot) = opengp150_core::user_fx_slot_from_id(sel_eid) {
            node.user_fx_slot_display_name(ufx_slot)
        } else if sel_c == 3 {
            let nam_idx = (node.dsp.slots[sel].params[opengp150_core::NAM_SLOT_PARAM_IDX]
                .clamp(0.0, opengp150_core::NAM_BANK as f32)
                + 0.5) as usize;
            node.nam_slot_display_name(nam_idx)
        } else if sel_c == 6 {
            let cab_idx = (node.dsp.slots[sel].params[opengp150_core::CAB_IR_SLOT_PARAM_IDX]
                .clamp(0.0, opengp150_core::CAB_IR_BANK as f32)
                + 0.5) as usize;
            node.cab_slot_display_name(cab_idx)
        } else if is_amp_mix_effect(sel_eid, sel) {
            let max_amix = (7 + opengp150_core::NAM_BANK) as f32;
            let a_idx = (node.dsp.slots[sel].params[0].clamp(0.0, max_amix) + 0.5) as usize;
            let b_idx = (node.dsp.slots[sel].params[6].clamp(0.0, max_amix) + 0.5) as usize;
            let name_a = if a_idx >= 8 {
                node.nam_slot_display_name(a_idx - 7)
            } else {
                opengp150_core::model_name(4, a_idx).1
            };
            let name_b = if b_idx >= 8 {
                node.nam_slot_display_name(b_idx - 7)
            } else {
                opengp150_core::model_name(4, b_idx).1
            };
            let sa = name_a.as_bytes();
            let sb = name_b.as_bytes();
            let ta = sa.len().min(10);
            model_lbl[..ta].copy_from_slice(&sa[..ta]);
            if ta + 2 < model_lbl.len() {
                model_lbl[ta] = b'+';
                let tb = sb.len().min(model_lbl.len() - ta - 1);
                model_lbl[ta + 1..ta + 1 + tb].copy_from_slice(&sb[..tb]);
            }
            ""
        } else {
            let mi = opengp150_core::effect_model_from_id(sel_eid, sel);
            opengp150_core::model_name(sel_c, mi).1
        };
        let sb = src_str.as_bytes();
        let cp = sb.len().min(model_lbl.len());
        model_lbl[..cp].copy_from_slice(&sb[..cp]);
    }
    model_lbl
}

pub struct FramebufferSink {
    pub pixels: Vec<u16>,
}

impl FramebufferSink {
    pub fn new() -> Self {
        Self {
            pixels: vec![0u16; LCD_WIDTH as usize * LCD_HEIGHT as usize],
        }
    }

    pub fn to_rgba_scaled(&self, scale: usize) -> (usize, usize, Vec<u8>) {
        let s = scale.clamp(1, 4);
        let sw = LCD_WIDTH as usize;
        let sh = LCD_HEIGHT as usize;
        let dw = sw * s;
        let dh = sh * s;
        let mut rgba = vec![255u8; dw * dh * 4];
        for y in 0..sh {
            for x in 0..sw {
                let p = self.pixels[y * sw + x];
                let r5 = (p >> 11) & 0x1F;
                let g6 = (p >> 5) & 0x3F;
                let b5 = p & 0x1F;
                let r = ((r5 << 3) | (r5 >> 2)) as u8;
                let g = ((g6 << 2) | (g6 >> 4)) as u8;
                let b = ((b5 << 3) | (b5 >> 2)) as u8;
                for sy in 0..s {
                    let row_off = (y * s + sy) * dw;
                    for sx in 0..s {
                        let di = (row_off + x * s + sx) * 4;
                        rgba[di] = r;
                        rgba[di + 1] = g;
                        rgba[di + 2] = b;
                        rgba[di + 3] = 255;
                    }
                }
            }
        }
        (dw, dh, rgba)
    }
}

impl Default for FramebufferSink {
    fn default() -> Self {
        Self::new()
    }
}

impl LcdSink for FramebufferSink {
    fn fill_solid(&mut self, x0: u16, y0: u16, x1: u16, y1: u16, color: u16) {
        let w = LCD_WIDTH as usize;
        let max_x = (x1 as usize).min(w - 1);
        let max_y = (y1 as usize).min(LCD_HEIGHT as usize - 1);
        let min_x = (x0 as usize).min(max_x);
        let min_y = (y0 as usize).min(max_y);
        for y in min_y..=max_y {
            let row = y * w;
            for x in min_x..=max_x {
                self.pixels[row + x] = color;
            }
        }
    }
}

fn adler32(data: &[u8]) -> u32 {
    let mut a: u32 = 1;
    let mut b: u32 = 0;
    for &byte in data {
        a = (a + byte as u32) % 65521;
        b = (b + a) % 65521;
    }
    (b << 16) | a
}

fn write_png_chunk(out: &mut Vec<u8>, kind: &[u8; 4], data: &[u8]) {
    out.extend_from_slice(&(data.len() as u32).to_be_bytes());
    out.extend_from_slice(kind);
    out.extend_from_slice(data);
    let mut crc_buf = Vec::with_capacity(4 + data.len());
    crc_buf.extend_from_slice(kind);
    crc_buf.extend_from_slice(data);
    out.extend_from_slice(&crc32_ieee(&crc_buf).to_be_bytes());
}

/// Minimal zero-dependency RGBA PNG encoder (stored zlib blocks + Adler-32 + CRC32).
pub fn write_png_rgba(path: &std::path::Path, width: usize, height: usize, rgba: &[u8]) -> Result<(), String> {
    if rgba.len() != width * height * 4 {
        return Err("RGBA buffer length mismatch".to_string());
    }
    let mut raw = Vec::with_capacity(height * (1 + width * 4));
    for y in 0..height {
        raw.push(0);
        let start = y * width * 4;
        raw.extend_from_slice(&rgba[start..start + width * 4]);
    }
    let mut zlib = Vec::with_capacity(raw.len() + (raw.len() / 65535 + 1) * 5 + 6);
    zlib.push(0x78);
    zlib.push(0x01);
    let chunks: Vec<&[u8]> = raw.chunks(65535).collect();
    for (idx, chunk) in chunks.iter().enumerate() {
        let is_last = u8::from(idx + 1 == chunks.len());
        zlib.push(is_last);
        let len = chunk.len() as u16;
        zlib.extend_from_slice(&len.to_le_bytes());
        zlib.extend_from_slice(&(!len).to_le_bytes());
        zlib.extend_from_slice(chunk);
    }
    zlib.extend_from_slice(&adler32(&raw).to_be_bytes());

    let mut png = Vec::with_capacity(zlib.len() + 64);
    png.extend_from_slice(b"\x89PNG\r\n\x1a\n");
    let mut ihdr = [0u8; 13];
    ihdr[0..4].copy_from_slice(&(width as u32).to_be_bytes());
    ihdr[4..8].copy_from_slice(&(height as u32).to_be_bytes());
    ihdr[8] = 8;
    ihdr[9] = 6;
    write_png_chunk(&mut png, b"IHDR", &ihdr);
    write_png_chunk(&mut png, b"IDAT", &zlib);
    write_png_chunk(&mut png, b"IEND", &[]);

    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent).map_err(|e| format!("mkdir failed: {e}"))?;
    }
    let mut f = File::create(path).map_err(|e| format!("create png failed: {e}"))?;
    f.write_all(&png).map_err(|e| format!("write png failed: {e}"))?;
    Ok(())
}

struct EmuRenderState<'a> {
    page: UiPage,
    selected_block: u8,
    param_cursor: u8,
    param_scroll: u8,
    param_editing: bool,
    global_subpage: Option<u8>,
    global_cursor: u8,
    global_eq_cursor: u8,
    exp_cursor: u8,
    drum_cursor: u8,
    exp_pct: u8,
    exp2_pct: u8,
    exp_cal_step: u8,
    exp_cal_target: u8,
    exp_draft: &'a ExpMenuDraft,
    save_banner: bool,
    bt_active: bool,
    save_name: &'a [u8; 16],
    save_cursor: u8,
    meter_level: u8,
    meter_clip: bool,
    preset_dirty: bool,
    gr_db_x10: u16,
    mode_toast: Option<&'a [u8]>,
    tap_tempo_active: bool,
    tap_blink_on: bool,
    stomp_help_open: bool,
    help_page: u8,
    auto_trim_rem_ms: u16,
    auto_trim_peak: f32,
    auto_trim_live_peak: f32,
    factory_reset_arm: bool,
    cpu_pct: u8,
    dsp_warn: u8,
    full_clear: bool,
    tuner_page: u8,
}

fn render_node_to_fb(
    node: &FwNode,
    fb: &mut FramebufferSink,
    cache: &mut UiRenderCache,
    rs: &EmuRenderState<'_>,
) {
    let sel = (rs.selected_block as usize).min(BLOCK_COUNT - 1);
    let mut cats = [0u8; BLOCK_COUNT];
    let mut amp_mix_mask = 0u16;
    let mut amp_mix_active = false;
    for i in 0..BLOCK_COUNT {
        let eid = node.dsp.slots[i].effect_id;
        cats[i] = effect_category_from_id(eid, i) as u8;
        if is_amp_mix_effect(eid, i) {
            amp_mix_mask |= 1 << i;
            if node.dsp.slots[i].enabled {
                amp_mix_active = true;
            }
        }
    }
    let sel_eid = node.dsp.slots[sel].effect_id;
    let model_lbl = build_selected_model_label(node, sel);
    let ui_global = if rs.page == UiPage::ExpMenu && rs.exp_cal_step == 0 {
        rs.exp_draft.draft
    } else {
        node.global
    };

    let li = (ui_global.active_setlist_idx as usize).min(opengp150_core::SETLIST_COUNT - 1);
    let sl = &node.setlist_bank.lists[li];
    let si = (ui_global.active_song_idx as usize).min(opengp150_core::SETLIST_MAX_SONGS - 1);
    let cnt = sl.song_count as usize;
    let next_name: &[u8] = if cnt > 1 {
        let ni = (si + 1) % cnt;
        &sl.songs[ni].name
    } else {
        b""
    };

    let mut eids = [0u32; BLOCK_COUNT];
    let mut params = [[0.0f32; opengp150_core::MAX_SLOT_PARAMS]; BLOCK_COUNT];
    let need_all_slots = matches!(
        rs.page,
        UiPage::StompGig
            | UiPage::Home
            | UiPage::CustomMain
            | UiPage::BlockParams
            | UiPage::QuickKnobMenu
    );
    if need_all_slots {
        for i in 0..BLOCK_COUNT {
            eids[i] = node.dsp.slots[i].effect_id;
            params[i] = node.dsp.slots[i].params;
        }
    }
    let ui = LcdUiState {
        slot: node.active_slot,
        preset_name: &node.active_preset[0x2c..0x3c],
        active_mask: node.dsp.active_mask(),
        empty_mask: node.dsp.empty_mask(),
        amp_mix_mask,
        amp_mix_active,
        order: &node.dsp.order,
        block_categories: &cats,
        block_routes: &node.dsp.routes,
        sample_rate: node.dsp.sample_rate,
        usb_configured: true,
        cpu_pct: rs.cpu_pct,
        dsp_warn: rs.dsp_warn,
        tuner_enabled: node.tuner.enabled,
        tuner_mode: node.tuner.mode,
        tuner_midi_note: node.tuner.note_idx,
        tuner_octave: node.tuner.octave,
        tuner_cents: node.tuner.cents,
        tuner_a4_hz: node.tuner.a4_hz,
        tuner_input_src: node.tuner.input_src,
        tuner_offset_cents: node.tuner.offset_cents,
        tuner_flat_semitones: node.tuner.flat_semitones,
        tuner_page: rs.tuner_page,
        drum_enabled: node.drum.enabled,
        drum_bpm: node.drum.bpm.min(255) as u8,
        drum_style: node.drum.style,
        drum_subdivision: node.drum.subdivision,
        drum_volume: node.drum.volume,
        drum_sync: node.drum.sync,
        drum_cursor: rs.drum_cursor,
        bootloader_mode: false,
        page: rs.page,
        selected_block: sel as u8,
        selected_effect_id: sel_eid,
        selected_model_label: &model_lbl,
        block_params: &node.dsp.slots[sel].params,
        param_cursor: rs.param_cursor,
        param_scroll: rs.param_scroll,
        param_editing: rs.param_editing,
        global: &ui_global,
        usb_loop_status: if node.global.usb_mode == opengp150_core::USB_MODE_FX_LOOP {
            2
        } else {
            0
        },
        usb_loop_diag: (0, 0),
        usb_loop_send_level: ((node.dsp.usb_loop_send_peak.clamp(0.0, 1.0) * 100.0) as u8).max(
            if rs.page == UiPage::BlockParams
                && effect_category_from_id(node.dsp.slots[sel].effect_id, sel)
                    == opengp150_core::CAT_USB_FX_LOOP
            {
                (rs.meter_level as u16 * 88 / 100) as u8
            } else {
                0
            },
        ),
        usb_loop_send_clip: node.dsp.usb_loop_send_clip()
            || (rs.meter_clip
                && rs.page == UiPage::BlockParams
                && effect_category_from_id(node.dsp.slots[sel].effect_id, sel)
                    == opengp150_core::CAT_USB_FX_LOOP),
        usb_loop_return_level: ((node.dsp.usb_loop_return_peak.clamp(0.0, 1.0) * 100.0) as u8).max(
            if rs.page == UiPage::BlockParams
                && effect_category_from_id(node.dsp.slots[sel].effect_id, sel)
                    == opengp150_core::CAT_USB_FX_LOOP
            {
                (rs.meter_level as u16 * 72 / 100) as u8
            } else {
                0
            },
        ),
        usb_loop_return_clip: node.dsp.usb_loop_return_clip(),
        ext_host: opengp150_core::ext_host::HostView::EMPTY,
        ext_host_cursor: 0,
        global_subpage: rs.global_subpage,
        global_cursor: rs.global_cursor,
        global_eq_cursor: rs.global_eq_cursor,
        exp_cursor: rs.exp_cursor,
        exp_pct: rs.exp_pct,
        exp_raw: ((rs.exp_pct as u32 * 4095) / 100) as u16,
        exp2_pct: rs.exp2_pct,
        exp2_raw: ((rs.exp2_pct as u32 * 4095) / 100) as u16,
        exp_cal_step: rs.exp_cal_step,
        exp_cal_target: rs.exp_cal_target,
        exp_draft_dirty: rs.exp_draft.dirty,
        save_banner: rs.save_banner,
        bt_active: rs.bt_active,
        save_name: rs.save_name,
        save_cursor: rs.save_cursor,
        meter_level: rs.meter_level,
        meter_clip: rs.meter_clip,
        input_meter_level: (rs.meter_level as u16 * 82 / 100) as u8,
        input_meter_peak: ((rs.meter_level as u16 * 82 / 100) + 6).min(100) as u8,
        input_meter_clip: rs.meter_clip,
        output_meter_peak: (rs.meter_level + 5).min(100),
        fssd_knobs: if need_all_slots {
            let targets = match rs.page {
                UiPage::StompGig => node.global.fssd_quick_knobs,
                UiPage::CustomMain => {
                    node.custom_lcd_screen(opengp150_core::CUSTOM_LCD_SCREEN_HOME).knob_targets
                }
                _ => node.global.home_quick_knobs,
            };
            build_custom_quick_knobs(
                targets,
                node.global.output_vol,
                node.dsp.tempo_bpm,
                node.global.input_level_db,
                &eids,
                &params,
                (rs.selected_block as usize).min(BLOCK_COUNT - 1),
                0xFF,
            )
        } else {
            [QuickKnobView::EMPTY; 3]
        },
        active_knob_flash: 0xFF,
        custom_lcd: match rs.page {
            UiPage::BlockParams => {
                node.custom_lcd_screen(opengp150_core::CUSTOM_LCD_SCREEN_FX_EDIT)
            }
            UiPage::StompGig => node.custom_lcd_screen(opengp150_core::CUSTOM_LCD_SCREEN_STOMP),
            _ => node.custom_lcd_screen(opengp150_core::CUSTOM_LCD_SCREEN_HOME),
        },
        custom_eids: if node.global.startup_view == opengp150_core::STARTUP_VIEW_CUSTOM
            || matches!(
                rs.page,
                UiPage::CustomMain | UiPage::QuickKnobMenu | UiPage::BlockParams | UiPage::StompGig
            )
        {
            Some(&eids)
        } else {
            None
        },
        custom_params: if node.global.startup_view == opengp150_core::STARTUP_VIEW_CUSTOM
            || matches!(rs.page, UiPage::CustomMain | UiPage::BlockParams | UiPage::StompGig)
        {
            Some(&params)
        } else {
            None
        },
        preset_dirty: rs.preset_dirty,
        gr_db_x10: rs.gr_db_x10,
        battery_pct: node.battery_pct,
        battery_charging: false,
        stomp_active_mask: node.stomp_active_mask(),
        midi_learn_active: false,
        clock_bpm: node.dsp.tempo_bpm,
        midi_cfg: &node.midi_cfg,
        ota_pct: None,
        active_scene: node.active_scenes.active_scene,
        looper: node.looper.status(node.dsp.sample_rate, LOOPER_MAX_SAMPLES),
        cpu_guard_banner: false,
        stomp_help_open: rs.stomp_help_open,
        help_page: rs.help_page,
        mode_toast: rs.mode_toast,
        tap_tempo_active: rs.tap_tempo_active,
        tap_blink_on: rs.tap_blink_on,
        exp1_b_active: node.exp1_b_active,
        setlist_name: &sl.name,
        setlist_song_idx: ui_global.active_song_idx,
        setlist_song_count: sl.song_count,
        setlist_now_name: &sl.songs[si].name,
        setlist_next_name: next_name,
        setlist_preset_idx: sl.songs[si].preset_idx as u16,
        setlist_scene_idx: sl.songs[si].default_scene,
        auto_trim_rem_ms: rs.auto_trim_rem_ms,
        auto_trim_peak: rs.auto_trim_peak,
        auto_trim_live_peak: rs.auto_trim_live_peak,
        auto_trim_rec_db: opengp150_core::recommend_gain_calibration_db(
            rs.auto_trim_peak,
            node.global.input_level_db,
        ),
        factory_reset_arm: rs.factory_reset_arm,
    };
    render_ui_frame(fb, cache, &ui, rs.full_clear);
}

fn build_demo_node() -> FwNode {
    let mut node = FwNode::new();
    node.init_defaults();
    node.setlist_bank = SetlistBank::defaults();
    node.global.footswitch_mode = 1;
    node.dsp.tempo_bpm = 120;
    node.battery_pct = 94;
    node.set_slot_power(9, true);
    node.set_slot_power(10, true);
    node.set_slot_power(4, true);
    node.set_slot_power(6, true);
    node.midi_cfg.stomps[0].enabled = true;
    node.midi_cfg.stomps[0].targets[0].kind = 1;
    node.midi_cfg.stomps[0].targets[0].slot = 9;
    node.midi_cfg.stomps[1].enabled = true;
    node.midi_cfg.stomps[1].targets[0].kind = 1;
    node.midi_cfg.stomps[1].targets[0].slot = 10;
    node.midi_cfg.stomps[2].enabled = true;
    node.midi_cfg.stomps[2].targets[0].kind = 2;
    node.midi_cfg.stomps[3].enabled = true;
    node.midi_cfg.stomps[3].targets[0].kind = 5;
    node
}

fn render_snapshot_fb(screen: &str) -> (String, FramebufferSink) {
    let mut node = build_demo_node();
    let mut fb = FramebufferSink::new();
    let mut cache = UiRenderCache::new();
    let exp_draft = {
        let mut d = ExpMenuDraft::new();
        d.begin(&node.global);
        d
    };
    let save_name = copy_preset_name_for_edit(&node.active_preset[0x2c..0x3c]);
    let key = screen.trim().to_ascii_lowercase();

    let page;
    let mut selected_block = 4u8;
    let mut param_cursor = 0u8;
    let mut global_subpage: Option<u8> = None;
    let mut global_cursor = 0u8;
    let mut auto_trim_rem_ms = 0u16;
    let mut auto_trim_peak = 0.0f32;
    let mut auto_trim_live_peak = 0.0f32;
    let mut meter_level = 36u8;
    let mut cpu_pct = 58u8;
    let mut dsp_warn = 0u8;
    let mut tuner_page = 0u8;
    let mut mode_toast: Option<&'static [u8]> = None;

    match key.as_str() {
        "home" => {
            node.global.footswitch_mode = 0;
            page = UiPage::Home;
            selected_block = 4;
            meter_level = 64;
        }
        "params" | "cab" => {
            node.global.startup_view = opengp150_core::STARTUP_VIEW_RIG_VIEW;
            page = UiPage::BlockParams;
            selected_block = 6; // CAB slot (shows IR Res, Out Mode, Dual Mics)
            node.set_slot_power(6, true);
        }
        "chain" | "editchain" => {
            page = UiPage::EditChain;
            selected_block = 4;
        }
        "global" | "global_grid" => {
            page = UiPage::GlobalMenu;
            global_subpage = None;
            global_cursor = 0;
        }
        "global_audio" => {
            page = UiPage::GlobalMenu;
            global_subpage = Some(0);
            global_cursor = 0;
        }
        "global_audio_adc" => {
            node.global.adc_input_mode = opengp150_core::ADC_INPUT_MODE_RIGHT_20DB;
            page = UiPage::GlobalMenu;
            global_subpage = Some(0);
            global_cursor = 1;
        }
        "usb_fx_loop_meters" => {
            node.global.usb_mode = opengp150_core::USB_MODE_FX_LOOP;
            node.set_slot_effect_id(
                8,
                opengp150_core::effect_id_for_model(opengp150_core::CAT_USB_FX_LOOP, 0),
            );
            node.set_slot_power(8, true);
            node.dsp.slots[8].params[opengp150_core::USB_FX_SEND_PARAM_IDX] = -3.5;
            node.dsp.slots[8].params[opengp150_core::USB_FX_RETURN_PARAM_IDX] = 2.0;
            node.dsp.usb_loop_send_peak = 0.96;
            node.dsp.usb_loop_send_clip_hold = 600;
            node.dsp.usb_loop_return_peak = 0.58;
            node.dsp.usb_loop_return_clip_hold = 0;
            page = UiPage::BlockParams;
            selected_block = 8;
            meter_level = 76;
        }
        "global_calib" => {
            page = UiPage::GlobalMenu;
            global_subpage = Some(1);
            global_cursor = 0;
        }
        "global_midi_exp" => {
            page = UiPage::GlobalMenu;
            global_subpage = Some(2);
            global_cursor = 0;
        }
        "global_engine" => {
            page = UiPage::GlobalMenu;
            global_subpage = Some(3);
            global_cursor = 0;
        }
        "global_looper" => {
            page = UiPage::GlobalMenu;
            global_subpage = Some(4);
            global_cursor = 0;
        }
        "global_system" => {
            page = UiPage::GlobalMenu;
            global_subpage = Some(5);
            global_cursor = 0;
        }
        "global_eq" => {
            page = UiPage::GlobalEqMenu;
        }
        "exp" | "exp_menu" => {
            page = UiPage::ExpMenu;
        }
        "save" | "save_prompt" => {
            page = UiPage::SavePrompt;
        }
        "help" | "help_guide" => {
            page = UiPage::HelpGuide;
        }
        "setlist" => {
            node.global.footswitch_mode = 4;
            page = UiPage::SetlistDeck;
        }
        "rhythm" | "drum" => {
            node.drum.enabled = true;
            node.drum.style = 14; // Odd 5/4
            node.drum.bpm = 132;
            node.drum.volume = 75;
            page = UiPage::DrumMenu;
        }
        "looper" => {
            page = UiPage::Looper;
            node.looper.state = LooperState::Playing;
            node.looper.loop_len = (node.dsp.sample_rate as usize) * 32;
            node.looper.pos = (node.dsp.sample_rate as usize) * 14;
            cpu_pct = 59;
            dsp_warn = 0;
        }
        "simplified" => {
            node.global.startup_view = opengp150_core::STARTUP_VIEW_SIMPLIFIED;
            node.global.footswitch_mode = 0;
            page = UiPage::Home;
            meter_level = 58;
        }
        "simplified_stomp_inline" => {
            node.global.startup_view = opengp150_core::STARTUP_VIEW_SIMPLIFIED;
            node.global.footswitch_mode = 1;
            page = UiPage::Home;
            selected_block = 4; // AMP
            meter_level = 58;
        }
        "amp_categories" => {
            node.global.startup_view = opengp150_core::STARTUP_VIEW_SIMPLIFIED;
            node.global.footswitch_mode = 0;
            node.set_slot_effect_id(4, opengp150_core::effect_id_for_model(4, 10)); // Brit Plex 68 (CRN)
            node.set_slot_power(4, true);
            page = UiPage::BlockParams;
            selected_block = 4;
            param_cursor = 0;
            meter_level = 60;
        }
        "pitch_shift" => {
            node.global.startup_view = opengp150_core::STARTUP_VIEW_SIMPLIFIED;
            node.set_slot_effect_id(0, opengp150_core::effect_id_for_model(0, 6)); // PITCH
            node.set_slot_power(0, true);
            node.dsp.slots[0].params[0] = 7.0; // +7 semitones
            node.dsp.slots[0].params[2] = 50.0;
            page = UiPage::BlockParams;
            selected_block = 0;
            param_cursor = 0;
        }
        "smart_harm" => {
            node.global.startup_view = opengp150_core::STARTUP_VIEW_SIMPLIFIED;
            node.set_slot_effect_id(0, opengp150_core::effect_id_for_model(0, 7)); // SMHARM
            node.set_slot_power(0, true);
            node.dsp.slots[0].params[0] = 4.0; // E
            node.dsp.slots[0].params[1] = 1.0; // Minor
            node.dsp.slots[0].params[2] = 5.0; // +3rd
            page = UiPage::BlockParams;
            selected_block = 0;
            param_cursor = 0;
        }
        "exp_pitch" => {
            node.global.startup_view = opengp150_core::STARTUP_VIEW_SIMPLIFIED;
            node.set_slot_effect_id(0, opengp150_core::effect_id_for_model(0, 8)); // EXPPCH
            node.set_slot_power(0, true);
            node.dsp.slots[0].params[0] = 65.0; // Sweep 65%
            node.dsp.slots[0].params[1] = 0.0;
            node.dsp.slots[0].params[2] = 12.0;
            node.dsp.slots[0].params[3] = 1.0; // 0->+12
            page = UiPage::BlockParams;
            selected_block = 0;
            param_cursor = 0;
        }
        "fs_settings" => {
            page = UiPage::GlobalMenu;
            global_subpage = Some(2); // MIDI/EXP
            global_cursor = 12; // scroll to Enabled Modes (En Stomp..En Setlist) + Hybrid Layout
        }
        "fx_grid" | "grid" | "rig_view" => {
            node.global.startup_view = opengp150_core::STARTUP_VIEW_RIG_VIEW;
            node.global.footswitch_mode = 0;
            page = UiPage::Home;
            selected_block = 4;
            meter_level = 54;
        }
        "fx_edit_knobs" | "fx_edit_k1" => {
            node.global.startup_view = opengp150_core::STARTUP_VIEW_SIMPLIFIED;
            page = UiPage::BlockParams;
            selected_block = 4;
            param_cursor = 0;
            meter_level = 60;
        }
        "fx_edit_k2" => {
            node.global.startup_view = opengp150_core::STARTUP_VIEW_SIMPLIFIED;
            page = UiPage::BlockParams;
            selected_block = 4;
            param_cursor = 1; // K2 active (Master)
            meter_level = 60;
        }
        "fx_edit_mid" => {
            node.global.startup_view = opengp150_core::STARTUP_VIEW_SIMPLIFIED;
            page = UiPage::BlockParams;
            selected_block = 4;
            node.dsp.slots[4].params[3] = 50.0;
            node.dsp.slots[4].params[4] = 62.0;
            node.dsp.slots[4].params[5] = 48.0;
            param_cursor = 4; // Page 2, K2 active (~mid values)
            meter_level = 60;
        }
        "fx_edit_max" => {
            node.global.startup_view = opengp150_core::STARTUP_VIEW_SIMPLIFIED;
            page = UiPage::BlockParams;
            selected_block = 4;
            node.dsp.slots[4].params[0] = 100.0;
            node.dsp.slots[4].params[1] = 100.0;
            node.dsp.slots[4].params[2] = 100.0;
            param_cursor = 2; // K3 active at max
            meter_level = 60;
        }
        "fx_edit_knobs_p2" => {
            node.global.startup_view = opengp150_core::STARTUP_VIEW_SIMPLIFIED;
            page = UiPage::BlockParams;
            selected_block = 4;
            param_cursor = 3; // Page 2 of 4
            meter_level = 60;
        }
        "tuner" | "tuner_fs" => {
            page = UiPage::Home;
            node.tuner.enabled = true;
            node.tuner.mode = 2; // MUTED
            node.tuner.note_idx = 10; // A#
            node.tuner.octave = 1;
            node.tuner.cents = 0;
            node.tuner.freq_hz = 58.27;
            tuner_page = 0;
            meter_level = 52;
        }
        "tuner_fs_p2" | "tuner_p2" => {
            page = UiPage::Home;
            node.tuner.enabled = true;
            node.tuner.mode = 0; // BYPASS
            node.tuner.note_idx = 4; // E
            node.tuner.octave = 2;
            node.tuner.cents = -14; // flat
            node.tuner.freq_hz = 81.75;
            tuner_page = 1;
            meter_level = 52;
        }
        "toast" | "mode_toast" => {
            node.global.footswitch_mode = 1;
            page = UiPage::StompGig;
            mode_toast = Some(FootswitchCtrl::mode_toast_label(1));
            meter_level = 46;
        }
        "custom" | "custom_lcd" | "custom_dashboard" => {
            node.global.startup_view = opengp150_core::STARTUP_VIEW_CUSTOM;
            let mut layout = opengp150_core::CustomLcdLayout::factory_template_for_screen(
                0,
                opengp150_core::CUSTOM_LCD_SCREEN_HOME,
            );
            layout.flags |= opengp150_core::CUSTOM_LCD_FLAG_ENABLED;
            node.set_custom_lcd_screen(opengp150_core::CUSTOM_LCD_SCREEN_HOME, layout);
            page = UiPage::CustomMain;
            meter_level = 68;
        }
        "custom_fx_edit" => {
            node.global.startup_view = opengp150_core::STARTUP_VIEW_CUSTOM;
            let mut layout = opengp150_core::CustomLcdLayout::default_for_screen(
                opengp150_core::CUSTOM_LCD_SCREEN_FX_EDIT,
            );
            layout.flags |= opengp150_core::CUSTOM_LCD_FLAG_ENABLED;
            node.set_custom_lcd_screen(opengp150_core::CUSTOM_LCD_SCREEN_FX_EDIT, layout);
            page = UiPage::BlockParams;
            selected_block = 4;
            meter_level = 62;
        }
        "custom_stomp" => {
            node.global.startup_view = opengp150_core::STARTUP_VIEW_CUSTOM;
            node.global.footswitch_mode = 1;
            let mut layout = opengp150_core::CustomLcdLayout::default_for_screen(
                opengp150_core::CUSTOM_LCD_SCREEN_STOMP,
            );
            layout.flags |= opengp150_core::CUSTOM_LCD_FLAG_ENABLED;
            node.set_custom_lcd_screen(opengp150_core::CUSTOM_LCD_SCREEN_STOMP, layout);
            page = UiPage::StompGig;
            meter_level = 50;
        }
        "quickknobs" | "quick_knobs" => {
            node.global.home_quick_knobs[0] = opengp150_core::qk_encode_slot_param(4, 0);
            node.global.fssd_quick_knobs[2] = opengp150_core::qk_encode_slot_param(9, 0);
            page = UiPage::QuickKnobMenu;
        }
        "autotrim" | "trim" => {
            page = UiPage::AutoTrimWizard;
            auto_trim_rem_ms = 2800;
            auto_trim_peak = 0.71;
            auto_trim_live_peak = 0.56;
        }
        _ => {
            node.global.footswitch_mode = 1;
            page = UiPage::StompGig;
            meter_level = 42;
        }
    }

    let rs = EmuRenderState {
        page,
        selected_block,
        param_cursor,
        param_scroll: 0,
        param_editing: false,
        global_subpage,
        global_cursor,
        global_eq_cursor: 0,
        exp_cursor: 0,
        drum_cursor: 0,
        exp_pct: 50,
        exp2_pct: 0,
        exp_cal_step: 0,
        exp_cal_target: 0,
        exp_draft: &exp_draft,
        save_banner: false,
        bt_active: false,
        save_name: &save_name,
        save_cursor: 0,
        meter_level,
        meter_clip: false,
        preset_dirty: false,
        gr_db_x10: 0,
        mode_toast,
        tap_tempo_active: false,
        tap_blink_on: false,
        stomp_help_open: false,
        help_page: 0,
        auto_trim_rem_ms,
        auto_trim_peak,
        auto_trim_live_peak,
        factory_reset_arm: false,
        cpu_pct,
        dsp_warn,
        full_clear: true,
        tuner_page,
    };
    render_node_to_fb(&node, &mut fb, &mut cache, &rs);
    (key, fb)
}

/// Renders the full-screen Stomp Deck LCD frame headlessly to a crisp `640x480` PNG.
pub fn run_headless_screenshot(path: &str) -> Result<(), String> {
    let (_, fb) = render_snapshot_fb("stomp");
    let (w, h, rgba) = fb.to_rgba_scaled(2);
    let p = std::path::Path::new(path);
    write_png_rgba(p, w, h, &rgba)?;
    println!("Saved GP-150 emulator screenshot: {} ({w}x{h})", p.display());
    Ok(())
}

/// Renders any supported emulator LCD screen (`home`, `stomp`, `params`, `chain`, `global`,
/// `global_grid`, `global_audio`, `global_calib`, `global_midi_exp`, `global_engine`,
/// `global_looper`, `global_system`, `setlist`, `rhythm`, `looper`, `tuner`, `autotrim`)
/// headlessly via `render_node_to_fb`.
pub fn run_headless_page_screenshot(screen: &str, path: &str) -> Result<(), String> {
    let (key, fb) = render_snapshot_fb(screen);
    let (w, h, rgba) = fb.to_rgba_scaled(2);
    let p = std::path::Path::new(path);
    write_png_rgba(p, w, h, &rgba)?;
    println!("Saved GP-150 emulator screenshot ({key}): {} ({w}x{h})", p.display());
    Ok(())
}

/// Renders `screen` into an RGB565 `320x240` framebuffer for automated parity tests.
pub fn render_emulator_screen_for_test(screen: &str) -> Vec<u16> {
    render_snapshot_fb(screen).1.pixels
}

struct EmulatorApp {
    node: FwNode,
    fb: FramebufferSink,
    cache: UiRenderCache,
    tex: Option<egui::TextureHandle>,
    fs_ctrl: FootswitchCtrl,
    exp_draft: ExpMenuDraft,
    start_instant: Instant,
    last_tick_ms: u32,
    page: UiPage,
    nav: LcdNavState,
    save_prev_page: UiPage,
    selected_block: u8,
    param_cursor: u8,
    param_scroll: u8,
    param_editing: bool,
    global_subpage: Option<u8>,
    global_cursor: u8,
    global_eq_cursor: u8,
    exp_cursor: u8,
    drum_cursor: u8,
    exp_pct: u8,
    exp2_pct: u8,
    exp_cal_step: u8,
    exp_cal_target: u8,
    save_name: [u8; 16],
    save_cursor: u8,
    save_banner_until_ms: u32,
    bt_active: bool,
    preset_dirty: bool,
    meter_level: u8,
    meter_clip: bool,
    gr_db_x10: u16,
    cpu_pct: u8,
    dsp_warn: u8,
    scale: usize,
    mode_toast_until_ms: u32,
    mode_toast_code: u8,
    stomp_help_open: bool,
    help_page: u8,
    factory_reset_arm: bool,
    auto_trim_until_ms: u32,
    auto_trim_peak: f32,
    auto_trim_live_peak: f32,
    strum_active: bool,
    synth_phase: f32,
    fs_a_down: bool,
    fs_b_down: bool,
    fs_ab_down: bool,
    recording_dir: Option<PathBuf>,
    rec_frame_idx: u32,
    last_rec_ms: u32,
    status_msg: String,
    dirty_full: bool,
    last_auto_trim_bucket: u16,
    last_song_idx: u8,
    tuner_page: u8,
    looper_return_page: UiPage,
}

impl EmulatorApp {
    fn new() -> Self {
        let node = build_demo_node();
        let boot_nav = LcdNavState::new_for_boot(node.global.startup_view, node.global.footswitch_mode);
        let mut exp_draft = ExpMenuDraft::new();
        exp_draft.begin(&node.global);
        let save_name = copy_preset_name_for_edit(&node.active_preset[0x2c..0x3c]);
        Self {
            node,
            fb: FramebufferSink::new(),
            cache: UiRenderCache::new(),
            tex: None,
            fs_ctrl: FootswitchCtrl::new(),
            exp_draft,
            start_instant: Instant::now(),
            last_tick_ms: 0,
            page: boot_nav.main_view,
            nav: boot_nav,
            save_prev_page: boot_nav.main_view,
            selected_block: 4,
            param_cursor: 0,
            param_scroll: 0,
            param_editing: false,
            global_subpage: None,
            global_cursor: 0,
            global_eq_cursor: 0,
            exp_cursor: 0,
            drum_cursor: 0,
            exp_pct: 50,
            exp2_pct: 0,
            exp_cal_step: 0,
            exp_cal_target: 0,
            save_name,
            save_cursor: 0,
            save_banner_until_ms: 0,
            bt_active: false,
            preset_dirty: false,
            meter_level: 0,
            meter_clip: false,
            gr_db_x10: 0,
            cpu_pct: 42,
            dsp_warn: 0,
            scale: 2,
            mode_toast_until_ms: 0,
            mode_toast_code: 0,
            stomp_help_open: false,
            help_page: 0,
            factory_reset_arm: false,
            auto_trim_until_ms: 0,
            auto_trim_peak: 0.0,
            auto_trim_live_peak: 0.0,
            strum_active: false,
            synth_phase: 0.0,
            fs_a_down: false,
            fs_b_down: false,
            fs_ab_down: false,
            recording_dir: None,
            rec_frame_idx: 0,
            last_rec_ms: 0,
            status_msg: "1:1 HW Emulator · Hold FS B=Mode · Hold FS A=Tap · Space=A+B Tuner".to_string(),
            dirty_full: true,
            last_auto_trim_bucket: 0,
            last_song_idx: 0,
            tuner_page: 0,
            looper_return_page: boot_nav.main_view,
        }
    }

    fn now_ms(&self) -> u32 {
        self.start_instant.elapsed().as_millis() as u32
    }

    fn clamp_param_menu(&mut self, was_editing_model: bool) {
        let sel = (self.selected_block as usize).min(BLOCK_COUNT - 1);
        let eid = self.node.dsp.slots[sel].effect_id;
        let (nc, ns) = opengp150_core::clamp_menu_after_effect_change(
            eid,
            sel,
            was_editing_model,
            self.param_cursor,
            self.param_scroll,
            5,
        );
        self.param_cursor = nc;
        self.param_scroll = ns;
    }

    fn tick_dsp(&mut self, now_ms: u32) {
        let dt_ms = now_ms.wrapping_sub(self.last_tick_ms).min(100);
        if dt_ms < 16 {
            return;
        }
        self.last_tick_ms = now_ms;

        // Run a few 64-sample audio blocks through the real DspEngine so meters, tuner & auto-trim live-update.
        let mut l = [0.0f32; 64];
        let mut r = [0.0f32; 64];
        let mut peak = 0.0f32;
        let sr = self.node.dsp.sample_rate.max(44_100) as f32;
        let blocks = if self.strum_active { 4 } else { 1 };
        for _ in 0..blocks {
            if self.strum_active {
                let inc = 82.41_f32 * core::f32::consts::TAU / sr;
                for i in 0..64 {
                    let s = (self.synth_phase.sin() * 0.45
                        + (self.synth_phase * 1.4983).sin() * 0.25
                        + (self.synth_phase * 2.0).sin() * 0.12)
                        * 0.85;
                    self.synth_phase = (self.synth_phase + inc) % core::f32::consts::TAU;
                    l[i] = s;
                    r[i] = s;
                    let a = s.abs();
                    if a > peak {
                        peak = a;
                    }
                }
            } else {
                l.fill(0.0);
                r.fill(0.0);
            }
            self.node.dsp.process_stereo_block(&mut l, &mut r);
        }

        let mut out_peak = 0.0f32;
        for i in 0..64 {
            out_peak = out_peak.max(l[i].abs()).max(r[i].abs());
        }
        self.meter_level = peak_to_meter_pct(out_peak);
        self.meter_clip = out_peak >= 0.99;

        if self.node.tuner.enabled {
            if self.strum_active {
                self.node.tuner.note_idx = 4; // E
                self.node.tuner.octave = 2;
                self.node.tuner.cents = 0;
                self.node.tuner.freq_hz = 82.41;
            } else {
                self.node.tuner.note_idx = 255;
                self.node.tuner.freq_hz = 0.0;
            }
        }

        if self.page == UiPage::AutoTrimWizard {
            self.auto_trim_live_peak = peak.max(self.auto_trim_live_peak * 0.88);
            if self.auto_trim_until_ms != 0 {
                if peak > self.auto_trim_peak {
                    self.auto_trim_peak = peak;
                }
                let rem = if self.auto_trim_until_ms.wrapping_sub(now_ms) < 0x8000_0000 {
                    self.auto_trim_until_ms.wrapping_sub(now_ms).min(5000) as u16
                } else {
                    self.auto_trim_until_ms = 0;
                    0
                };
                let bucket = rem / 100;
                if bucket != self.last_auto_trim_bucket || self.strum_active {
                    self.last_auto_trim_bucket = bucket;
                    self.dirty_full = true;
                }
            } else if self.strum_active {
                self.dirty_full = true;
            }
        }

        if self.node.looper.state == LooperState::Playing
            || self.node.looper.state == LooperState::Recording
            || self.node.looper.state == LooperState::Overdubbing
        {
            let step = ((sr * dt_ms as f32) / 1000.0) as usize;
            if self.node.looper.state == LooperState::Recording {
                self.node.looper.loop_len =
                    (self.node.looper.loop_len + step).min(LOOPER_MAX_SAMPLES);
                self.node.looper.pos = self.node.looper.loop_len;
            } else if self.node.looper.loop_len > 0 {
                self.node.looper.pos = (self.node.looper.pos + step) % self.node.looper.loop_len;
            }
        }

        let mp = self.node.dsp.measured_cpu_pct;
        if mp > 0.1 {
            self.cpu_pct = mp.clamp(0.0, 100.0) as u8;
        }
        self.dsp_warn = if self.cpu_pct >= 88 {
            2
        } else if self.cpu_pct >= 70 {
            1
        } else {
            0
        };
    }

    fn apply_para_turn(&mut self, delta: i8, now_ms: u32) {
        if delta == 0 {
            return;
        }
        if self.node.tuner.enabled {
            self.tuner_page ^= 1;
            return;
        }
        match self.page {
            UiPage::Home => {
                self.selected_block =
                    step_selected_in_order(&self.node.dsp.order, self.selected_block, delta);
                self.clamp_param_menu(false);
            }
            UiPage::StompGig | UiPage::CustomMain => {
                // Dedicated PARA turn on FSSD / Custom: browse presets directly — never move Home block cursor!
                let cur = self.node.active_slot as i32;
                let next = ((cur - 1 + delta as i32).rem_euclid(99) + 1) as u16;
                self.node.switch_preset(next);
                self.preset_dirty = false;
                self.dirty_full = true;
            }
            UiPage::EditChain => {
                if self.param_editing {
                    move_slot_in_order(&mut self.node, self.selected_block as usize, delta);
                    self.preset_dirty = true;
                } else {
                    self.selected_block =
                        step_selected_in_order(&self.node.dsp.order, self.selected_block, delta);
                    self.clamp_param_menu(false);
                }
            }
            UiPage::BlockParams => {
                let sel = (self.selected_block as usize).min(BLOCK_COUNT - 1);
                let eid = self.node.dsp.slots[sel].effect_id;
                let descs = effect_param_descs(eid, sel);
                let is_rotary_edit = opengp150_core::is_rotary_block_edit(
                    self.node.global.startup_view,
                    eid,
                    sel,
                );
                if is_rotary_edit {
                    let count = descs.len();
                    let cur_page = (self.param_cursor as usize) / 3;
                    if let Some(model_row_idx) =
                        opengp150_core::block_para_model_desc_index(eid, sel)
                    {
                        adjust_block_param(&mut self.node, sel, model_row_idx, delta);
                        let new_eid = self.node.dsp.slots[sel].effect_id;
                        let new_count = effect_param_descs(new_eid, sel).len();
                        let max_page = new_count.saturating_sub(1) / 3;
                        self.param_cursor = (cur_page.min(max_page) * 3)
                            .min(new_count.saturating_sub(1)) as u8;
                        self.param_scroll = 0;
                        self.param_editing = false;
                        self.preset_dirty = true;
                    } else if count > 0 {
                        let total_pages = count.div_ceil(3).max(1);
                        let next_page = (cur_page as i32 + delta as i32)
                            .rem_euclid(total_pages as i32) as usize;
                        self.param_cursor = (next_page * 3).min(count.saturating_sub(1)) as u8;
                        self.param_editing = false;
                    }
                } else if self.param_editing {
                    let was_model = descs
                        .get(self.param_cursor as usize)
                        .is_some_and(|d| d.unit == opengp150_core::ParamUnit::ModelIndex);
                    adjust_block_param(&mut self.node, sel, self.param_cursor as usize, delta);
                    self.clamp_param_menu(was_model);
                    self.preset_dirty = true;
                } else if !descs.is_empty() {
                    let count = descs.len();
                    let cat = effect_category_from_id(eid, sel);
                    let ir_val = self.node.dsp.slots[sel].params[opengp150_core::CAB_IR_SLOT_PARAM_IDX];
                    let nam_pwr = self.node.dsp.slots[sel].params[opengp150_core::NAM_PWR_AMP_PARAM_IDX];
                    let step_dir = if delta >= 0 { 1i16 } else { -1i16 };
                    let mut next_cur = ((self.param_cursor as i16 + step_dir)
                        .rem_euclid(count as i16)) as usize;
                    for _ in 0..count {
                        let d = &descs[next_cur];
                        if !opengp150_core::is_cab_param_disabled_for_ir(cat, d.param_idx, ir_val)
                            && !opengp150_core::is_nam_power_param_disabled(cat, d.param_idx, nam_pwr)
                        {
                            break;
                        }
                        next_cur = ((next_cur as i16 + step_dir).rem_euclid(count as i16)) as usize;
                    }
                    self.param_cursor = next_cur as u8;
                    self.clamp_param_menu(false);
                }
            }
            UiPage::GlobalMenu => match self.global_subpage {
                None => {
                    self.factory_reset_arm = false;
                    self.global_cursor = ((self.global_cursor as i16 + delta as i16)
                        .rem_euclid(GLOBAL_CATEGORY_COUNT as i16))
                        as u8;
                }
                Some(cat) => {
                    let items = global_category_items(cat);
                    if self.param_editing {
                        let cur = global_subpage_item_idx(cat, self.global_cursor);
                        if cur == 7 {
                            self.bt_active = !self.bt_active;
                        } else if adjust_global_item(&mut self.node, cur, delta) && cur == 32 {
                            let target = LcdNavState::new_for_boot(
                                self.node.global.startup_view,
                                self.node.global.footswitch_mode,
                            )
                            .main_view;
                            self.nav.set_main_view(target);
                        }
                    } else {
                        self.factory_reset_arm = false;
                        self.global_cursor = ((self.global_cursor as i16 + delta as i16)
                            .rem_euclid(items.len() as i16))
                            as u8;
                    }
                }
            },
            UiPage::GlobalEqMenu => {
                if self.param_editing {
                    let _ = adjust_global_eq_item(&mut self.node, self.global_eq_cursor as usize, delta);
                } else {
                    self.global_eq_cursor = ((self.global_eq_cursor as i16 + delta as i16)
                        .rem_euclid(GLOBAL_EQ_MENU_ITEMS as i16))
                        as u8;
                }
            }
            UiPage::QuickKnobMenu => {
                if self.param_editing {
                    let row = self.global_eq_cursor as usize;
                    let mut eids = [0u32; BLOCK_COUNT];
                    for i in 0..BLOCK_COUNT {
                        eids[i] = self.node.dsp.slots[i].effect_id;
                    }
                    if row < 3 {
                        self.node.global.home_quick_knobs[row] = step_valid_quick_knob_target(
                            self.node.global.home_quick_knobs[row],
                            delta,
                            &eids,
                        );
                    } else if row < 6 {
                        let i = row - 3;
                        self.node.global.fssd_quick_knobs[i] = step_valid_quick_knob_target(
                            self.node.global.fssd_quick_knobs[i],
                            delta,
                            &eids,
                        );
                    } else if row < 9 {
                        let i = row - 6;
                        self.node.custom_lcd.knob_targets[i] = step_valid_quick_knob_target(
                            self.node.custom_lcd.knob_targets[i],
                            delta,
                            &eids,
                        );
                    }
                } else {
                    self.global_eq_cursor = ((self.global_eq_cursor as i16 + delta as i16)
                        .rem_euclid(QUICK_KNOB_MENU_ITEMS as i16))
                        as u8;
                }
            }
            UiPage::ExpMenu => {
                if self.exp_cal_step == 0 {
                    if self.param_editing {
                        let _ = self.exp_draft.step_item(self.exp_cursor as usize, delta);
                    } else {
                        self.exp_cursor = ((self.exp_cursor as i16 + delta as i16)
                            .rem_euclid(EXP_MENU_ITEMS as i16))
                            as u8;
                    }
                }
            }
            UiPage::DrumMenu => {
                if self.param_editing {
                    match self.drum_cursor {
                        0 => self.node.drum.enabled = !self.node.drum.enabled,
                        1 => {
                            self.node.drum.style = ((self.node.drum.style as i16 + delta as i16)
                                .rem_euclid(opengp150_core::drums::DRUM_STYLE_COUNT as i16))
                                as u8;
                        }
                        2 => {
                            let bpm = (self.node.drum.bpm as i32 + delta as i32).clamp(40, 250) as u16;
                            self.node.set_drum_bpm(bpm);
                        }
                        3 => {
                            self.node.drum.subdivision =
                                ((self.node.drum.subdivision as i16 + delta as i16)
                                    .rem_euclid(opengp150_core::drums::DRUM_SUBDIV_COUNT as i16))
                                    as u8;
                        }
                        4 => {
                            self.node.drum.volume =
                                (self.node.drum.volume as i32 + delta as i32).clamp(0, 100) as u8;
                        }
                        _ => self.node.set_drum_sync(!self.node.drum.sync),
                    }
                } else {
                    self.drum_cursor = ((self.drum_cursor as i16 + delta as i16)
                        .rem_euclid(DRUM_MENU_ITEMS as i16)) as u8;
                }
            }
            UiPage::SetlistDeck => {
                if self.node.step_setlist_song(delta as i32) {
                    self.clamp_param_menu(false);
                    self.dirty_full = true;
                }
            }
            UiPage::SavePrompt => {
                let c = (self.save_cursor as usize).min(15);
                self.save_name[c] = step_save_char(self.save_name[c], delta);
            }
            UiPage::HelpGuide => {
                let d = if delta >= 0 { 1i16 } else { -1i16 };
                self.help_page = ((self.help_page as i16 + d).rem_euclid(HELP_GUIDE_PAGES as i16)) as u8;
                self.dirty_full = true;
            }
            UiPage::Looper | UiPage::AutoTrimWizard => {}
        }
        let _ = now_ms;
    }

    fn apply_para_push(&mut self, now_ms: u32) {
        if self.node.tuner.enabled {
            self.tuner_page ^= 1;
            return;
        }
        match self.page {
            UiPage::Home => {
                self.nav.record_enter_overlay(UiPage::Home);
                self.page = UiPage::BlockParams;
                self.param_editing = false;
                self.clamp_param_menu(false);
                self.dirty_full = true;
            }
            UiPage::BlockParams => {
                let sel = (self.selected_block as usize).min(BLOCK_COUNT - 1);
                let eid = self.node.dsp.slots[sel].effect_id;
                if opengp150_core::is_rotary_block_edit(
                    self.node.global.startup_view,
                    eid,
                    sel,
                ) {
                    let count = effect_param_descs(eid, sel).len();
                    let total_pages = count.div_ceil(3).max(1);
                    let next_page = ((self.param_cursor as usize / 3) + 1) % total_pages;
                    self.param_cursor = (next_page * 3).min(count.saturating_sub(1)) as u8;
                    self.param_editing = false;
                } else {
                    self.param_editing = !self.param_editing;
                }
            }
            UiPage::EditChain | UiPage::GlobalEqMenu | UiPage::DrumMenu => {
                self.param_editing = !self.param_editing;
            }
            UiPage::QuickKnobMenu => match self.global_eq_cursor as usize {
                9 => {
                    self.node.global.home_quick_knobs = opengp150_core::DEFAULT_HOME_QUICK_KNOBS;
                    self.status_msg = "Reset Rig Quick Knobs to defaults".to_string();
                }
                10 => {
                    self.node.global.fssd_quick_knobs = opengp150_core::DEFAULT_FSSD_QUICK_KNOBS;
                    self.status_msg = "Reset Simplified Quick Knobs to defaults".to_string();
                }
                11 => {
                    self.node.custom_lcd.knob_targets = opengp150_core::DEFAULT_FSSD_QUICK_KNOBS;
                    self.status_msg = "Reset Custom Quick Knobs to defaults".to_string();
                }
                _ => {
                    self.param_editing = !self.param_editing;
                }
            },
            UiPage::GlobalMenu => match self.global_subpage {
                None => {
                    let cat = self.global_cursor.min((GLOBAL_CATEGORY_COUNT - 1) as u8);
                    self.global_subpage = Some(cat);
                    self.global_cursor = 0;
                    self.param_editing = false;
                    self.factory_reset_arm = false;
                    self.dirty_full = true;
                }
                Some(cat) => match global_subpage_item_idx(cat, self.global_cursor) {
                    12 => {
                        self.page = UiPage::GlobalEqMenu;
                        self.param_editing = false;
                        self.dirty_full = true;
                    }
                    33 => {
                        self.page = UiPage::QuickKnobMenu;
                        self.global_eq_cursor = 0;
                        self.param_editing = false;
                        self.dirty_full = true;
                    }
                    13 => {
                        self.page = UiPage::ExpMenu;
                        self.exp_draft.begin(&self.node.global);
                        self.param_editing = false;
                        self.dirty_full = true;
                    }
                    24 => {
                        self.page = UiPage::Looper;
                        self.param_editing = false;
                        self.dirty_full = true;
                    }
                    25 => {
                        self.page = UiPage::HelpGuide;
                        self.help_page = 0;
                        self.param_editing = false;
                        self.dirty_full = true;
                    }
                    26 => {
                        self.status_msg = "DFU Mode requested (simulated — no hardware reboot)".to_string();
                    }
                    27 => {
                        self.page = UiPage::AutoTrimWizard;
                        self.auto_trim_until_ms = now_ms.wrapping_add(5000);
                        self.auto_trim_peak = 0.0;
                        self.auto_trim_live_peak = 0.0;
                        self.param_editing = false;
                        self.dirty_full = true;
                    }
                    28 => {
                        if !self.factory_reset_arm {
                            self.factory_reset_arm = true;
                            self.status_msg = "Factory Reset ARMED — push PARA again to confirm".to_string();
                        } else {
                            self.factory_reset_arm = false;
                            self.node.perform_factory_reset(2);
                            self.node.setlist_bank = SetlistBank::defaults();
                            self.page = UiPage::Home;
                            self.global_subpage = None;
                            self.selected_block = 0;
                            self.param_editing = false;
                            self.preset_dirty = false;
                            self.dirty_full = true;
                            self.status_msg = "Factory Reset complete (simulated)".to_string();
                        }
                    }
                    cur if matches!(cur, 2 | 3 | 7 | 11 | 14 | 15 | 16 | 18 | 19 | 20 | 21 | 22 | 23 | 29 | 31 | 32 | 34 | 35 | 36 | 37 | 38 | 39 | 40) => {
                        if cur == 7 {
                            self.bt_active = !self.bt_active;
                        } else if adjust_global_item(&mut self.node, cur, 1) && cur == 32 {
                            let target = LcdNavState::new_for_boot(
                                self.node.global.startup_view,
                                self.node.global.footswitch_mode,
                            )
                            .main_view;
                            self.nav.set_main_view(target);
                        }
                    }
                    _ => {
                        self.param_editing = !self.param_editing;
                    }
                },
            },
            UiPage::ExpMenu => {
                let cur = self.exp_cursor as usize;
                if self.exp_cal_step != 0 {
                    let cal_tgt = self.exp_cal_target.min(1);
                    let cal_pct = if cal_tgt == 0 { self.exp_pct } else { self.exp2_pct };
                    let cal_raw = ((cal_pct as u32 * 4095) / 100) as u16;
                    if self.exp_cal_step == 1 {
                        if cal_tgt == 0 {
                            self.node.global.exp_cal_min = cal_raw;
                        } else {
                            self.node.global.exp2_cal_min = cal_raw;
                        }
                        self.exp_cal_step = 2;
                    } else if self.exp_cal_step == 2 {
                        let min_v = if cal_tgt == 0 {
                            self.node.global.exp_cal_min
                        } else {
                            self.node.global.exp2_cal_min
                        };
                        let max_v = if cal_raw.abs_diff(min_v) < 16 {
                            if min_v <= 4079 { min_v + 16 } else { min_v - 16 }
                        } else {
                            cal_raw
                        };
                        if cal_tgt == 0 {
                            self.node.global.exp_cal_max = max_v;
                            self.exp_cal_step = 3;
                        } else {
                            self.node.global.exp2_cal_max = max_v;
                            self.exp_cal_step = 0;
                            self.exp_draft.begin(&self.node.global);
                        }
                    } else {
                        self.node.global.exp1_toe_cal_raw = cal_raw.min(4095);
                        self.exp_cal_step = 0;
                        self.exp_draft.begin(&self.node.global);
                        self.status_msg = format!("Captured EXP1 Hard Press: {cal_raw}");
                    }
                    self.dirty_full = true;
                } else if cur == 6 || cur == 10 {
                    self.exp_cal_target = u8::from(cur == 10);
                    self.exp_cal_step = 1;
                    self.param_editing = false;
                    self.exp_draft.cancel(&self.node.global);
                } else if cur == 16 {
                    self.exp_cal_target = 0;
                    self.exp_cal_step = 3;
                    self.param_editing = false;
                    self.exp_draft.cancel(&self.node.global);
                } else if self.param_editing || self.exp_draft.dirty {
                    self.param_editing = false;
                    let _ = self.exp_draft.commit_into(&mut self.node, self.exp_pct, self.exp2_pct);
                } else {
                    self.param_editing = true;
                }
            }
            UiPage::SetlistDeck => {
                self.page = self.nav.enter_home_from(UiPage::SetlistDeck);
                self.dirty_full = true;
            }
            UiPage::AutoTrimWizard => {
                let rec = opengp150_core::recommend_gain_calibration_db(
                    self.auto_trim_peak,
                    self.node.global.input_level_db,
                );
                if self.auto_trim_peak >= 0.001 {
                    self.node.global.input_level_db = rec;
                    self.status_msg = format!("Applied Gain Calibration: {rec:+} dB");
                }
                self.auto_trim_until_ms = 0;
                self.global_subpage = Some(1);
                self.page = UiPage::GlobalMenu;
                self.dirty_full = true;
            }
            UiPage::SavePrompt => {
                self.save_cursor = (self.save_cursor + 1) % 16;
            }
            UiPage::Looper => {
                self.node.looper_action(2); // Undo
            }
            UiPage::HelpGuide => {
                self.help_page = (self.help_page + 1) % HELP_GUIDE_PAGES;
                self.dirty_full = true;
            }
            UiPage::CustomMain => {
                self.apply_custom_btn_action(1); // btn_map[1] = PARA_PRESS
            }
            UiPage::StompGig => {
                if self.stomp_help_open {
                    self.stomp_help_open = false;
                } else {
                    self.page = self.nav.enter_home_from(UiPage::StompGig);
                }
                self.dirty_full = true;
            }
        }
    }

    fn apply_back(&mut self) {
        if self.node.tuner.enabled {
            self.node.tuner.enabled = false;
            self.page = self.nav.pop_tuner_return();
            self.dirty_full = true;
        } else if self.page == UiPage::StompGig && self.stomp_help_open {
            self.stomp_help_open = false;
            self.dirty_full = true;
        } else if self.page == UiPage::GlobalMenu && self.factory_reset_arm {
            self.factory_reset_arm = false;
            self.status_msg = "Factory Reset cancelled".to_string();
        } else if self.page == UiPage::GlobalMenu && self.param_editing {
            self.param_editing = false;
        } else if self.page == UiPage::GlobalMenu && self.global_subpage.is_some() {
            let cat = self.global_subpage.unwrap_or(0);
            self.global_subpage = None;
            self.global_cursor = cat.min((GLOBAL_CATEGORY_COUNT - 1) as u8);
            self.param_editing = false;
            self.factory_reset_arm = false;
            self.dirty_full = true;
        } else if self.page == UiPage::ExpMenu && self.exp_cal_step != 0 {
            self.exp_cal_step = 0;
            self.exp_draft.begin(&self.node.global);
            self.dirty_full = true;
        } else if self.page == UiPage::ExpMenu && self.exp_draft.dirty {
            self.exp_draft.cancel(&self.node.global);
            self.param_editing = false;
        } else if self.page == UiPage::AutoTrimWizard {
            self.auto_trim_until_ms = 0;
            self.global_subpage = Some(1);
            self.page = UiPage::GlobalMenu;
            self.dirty_full = true;
        } else if self.page == UiPage::SavePrompt {
            self.page = self.save_prev_page;
            self.dirty_full = true;
        } else if self.page == UiPage::QuickKnobMenu && self.param_editing {
            self.param_editing = false;
        } else if self.page == UiPage::QuickKnobMenu {
            self.page = UiPage::GlobalMenu;
            self.global_subpage = Some(5);
            self.param_editing = false;
            self.dirty_full = true;
        } else if self.page == UiPage::GlobalEqMenu || self.page == UiPage::ExpMenu || self.page == UiPage::HelpGuide {
            self.page = UiPage::GlobalMenu;
            self.param_editing = false;
            self.dirty_full = true;
        } else if self.page == UiPage::Home {
            if self.node.global.footswitch_mode == 4 {
                self.page = UiPage::SetlistDeck;
                self.dirty_full = true;
            } else if let Some(target) = self.nav.back_from_home(self.node.global.footswitch_mode) {
                self.page = target;
                self.dirty_full = true;
            }
        } else if self.page == UiPage::CustomMain {
            self.apply_custom_btn_action(2); // btn_map[2] = BACK (Auto stays safely on CustomMain)
        } else if self.page == UiPage::StompGig {
            // Stay on Stomp Deck (never jump into Home / Original on BACK)
        } else {
            self.page = self.nav.pop_return_screen();
            self.param_editing = false;
            self.dirty_full = true;
        }
    }

    fn apply_knob(&mut self, idx: usize, delta: i8) {
        if delta == 0 {
            return;
        }
        if self.node.tuner.enabled {
            if (self.tuner_page & 1) == 0 {
                match idx {
                    0 => self.node.tuner.input_src = if self.node.tuner.input_src == 0 { 1 } else { 0 },
                    1 => {
                        self.node.tuner.a4_hz = (self.node.tuner.a4_hz as i32 + delta.signum() as i32)
                            .clamp(430, 450) as u16;
                    }
                    _ => {
                        self.node.tuner.offset_cents = (self.node.tuner.offset_cents as i32 + delta as i32)
                            .clamp(-50, 50) as i8;
                    }
                }
            } else {
                match idx {
                    0 => {
                        self.node.tuner.mode = ((self.node.tuner.mode as i16 + delta.signum() as i16)
                            .rem_euclid(3)) as u8;
                    }
                    1 => {
                        self.node.tuner.flat_semitones = (self.node.tuner.flat_semitones as i16
                            + delta.signum() as i16)
                            .clamp(0, 4) as u8;
                    }
                    _ => {
                        self.node.global.input_level_db = (self.node.global.input_level_db as i32
                            + delta as i32)
                            .clamp(-20, 20) as i8;
                    }
                }
            }
            return;
        }
        match self.page {
            UiPage::StompGig | UiPage::Home | UiPage::CustomMain => {
                let target_id = match self.page {
                    UiPage::StompGig => self.node.global.fssd_quick_knobs[idx.min(2)],
                    UiPage::CustomMain => self.node.custom_lcd.knob_targets[idx.min(2)],
                    _ => self.node.global.home_quick_knobs[idx.min(2)],
                };
                let mut eids = [0u32; BLOCK_COUNT];
                for i in 0..BLOCK_COUNT {
                    eids[i] = self.node.dsp.slots[i].effect_id;
                }
                let sel = (self.selected_block as usize).min(BLOCK_COUNT - 1);
                match resolve_quick_knob_target(target_id, &eids, sel) {
                    QuickKnobTarget::OutputVol => {
                        self.node.global.output_vol =
                            (self.node.global.output_vol as i32 + delta as i32).clamp(0, 100) as u8;
                    }
                    QuickKnobTarget::Bpm => {
                        let bpm = (self.node.dsp.tempo_bpm.clamp(40, 240) as i32 + delta as i32)
                            .clamp(40, 240) as u16;
                        self.node.set_drum_bpm(bpm);
                        self.node.dsp.tempo_bpm = bpm;
                    }
                    QuickKnobTarget::InputDb => {
                        self.node.global.input_level_db =
                            (self.node.global.input_level_db as i32 + delta as i32)
                                .clamp(-20, 20) as i8;
                    }
                    QuickKnobTarget::SlotParam { slot, desc_idx } => {
                        adjust_block_param(&mut self.node, slot, desc_idx, delta);
                        self.preset_dirty = true;
                    }
                    QuickKnobTarget::Absent => {}
                }
            }
            UiPage::BlockParams => {
                let sel = (self.selected_block as usize).min(BLOCK_COUNT - 1);
                let eid = self.node.dsp.slots[sel].effect_id;
                if effect_category_from_id(eid, sel) == opengp150_core::CAT_USB_FX_LOOP {
                    let step = if self.node.global.fine_param_step { 0.1f32 } else { 0.5f32 };
                    if idx == 1 || idx == 2 {
                        let p_idx = if idx == 1 {
                            opengp150_core::USB_FX_SEND_PARAM_IDX
                        } else {
                            opengp150_core::USB_FX_RETURN_PARAM_IDX
                        };
                        let cur = self.node.dsp.slots[sel].params[p_idx];
                        let base = if cur.is_finite() { cur } else { 0.0 };
                        self.node.dsp.slots[sel].params[p_idx] = (base + delta as f32 * step)
                            .clamp(
                                opengp150_core::USB_FX_LEVEL_MIN_DB,
                                opengp150_core::USB_FX_LEVEL_MAX_DB,
                            );
                        self.preset_dirty = true;
                    }
                    return;
                }
                let descs = effect_param_descs(eid, sel);
                let is_rotary_edit = opengp150_core::is_rotary_block_edit(
                    self.node.global.startup_view,
                    eid,
                    sel,
                );
                let base = if is_rotary_edit {
                    ((self.param_cursor as usize) / 3) * 3
                } else {
                    self.param_scroll as usize
                };
                let row = base + idx.min(2);
                if row < descs.len() {
                    if is_rotary_edit {
                        self.param_cursor = row as u8;
                    }
                    let was_model = descs[row].unit == opengp150_core::ParamUnit::ModelIndex;
                    adjust_block_param(&mut self.node, sel, row, delta);
                    if !is_rotary_edit {
                        self.clamp_param_menu(was_model);
                    }
                    self.preset_dirty = true;
                }
            }
            UiPage::GlobalMenu => match self.global_subpage {
                None => {
                    self.global_cursor = ((self.global_cursor as i16 + delta as i16)
                        .rem_euclid(GLOBAL_CATEGORY_COUNT as i16)) as u8;
                }
                Some(cat) => {
                    let items = global_category_items(cat);
                    let cur = (self.global_cursor as usize).min(items.len().saturating_sub(1));
                    let scroll = opengp150_core::lcd_ui::global_subpage_item_scroll(cat, cur);
                    if let Some(&item_idx_u8) = items.get(scroll + idx.min(2)) {
                        let item_idx = item_idx_u8 as usize;
                        if item_idx == 7 {
                            self.bt_active = !self.bt_active;
                        } else if adjust_global_item(&mut self.node, item_idx, delta) && item_idx == 32 {
                            let target = LcdNavState::new_for_boot(
                                self.node.global.startup_view,
                                self.node.global.footswitch_mode,
                            )
                            .main_view;
                            self.nav.set_main_view(target);
                        }
                    }
                }
            },
            UiPage::GlobalEqMenu => {
                let cur = (self.global_eq_cursor as usize).min(GLOBAL_EQ_MENU_ITEMS - 1);
                let scroll = cur.saturating_sub(3);
                let _ = adjust_global_eq_item(&mut self.node, scroll + idx.min(2), delta);
            }
            UiPage::ExpMenu => {
                if self.exp_cal_step == 0 {
                    let cur = (self.exp_cursor as usize).min(EXP_MENU_ITEMS - 1);
                    let scroll = cur.saturating_sub(4);
                    let _ = self.exp_draft.step_item(scroll + idx.min(2), delta);
                }
            }
            UiPage::Looper => match idx {
                0 => self.node.looper.post_fx = !self.node.looper.post_fx,
                1 => {
                    self.node.looper.level_pct =
                        (self.node.looper.level_pct as i32 + delta as i32).clamp(0, 100) as u8;
                }
                _ => {
                    self.node.looper.feedback_pct =
                        (self.node.looper.feedback_pct as i32 + delta as i32).clamp(0, 100) as u8;
                }
            },
            UiPage::AutoTrimWizard => {
                if idx == 2 {
                    self.node.global.input_level_db =
                        (self.node.global.input_level_db as i32 + delta as i32).clamp(-20, 20) as i8;
                }
            }
            UiPage::QuickKnobMenu => {
                let cur = (self.global_eq_cursor as usize).min(QUICK_KNOB_MENU_ITEMS - 1);
                let scroll = cur.saturating_sub(4);
                let row = scroll + idx;
                let mut eids = [0u32; BLOCK_COUNT];
                for i in 0..BLOCK_COUNT {
                    eids[i] = self.node.dsp.slots[i].effect_id;
                }
                if row < 3 {
                    self.node.global.home_quick_knobs[row] = step_valid_quick_knob_target(
                        self.node.global.home_quick_knobs[row],
                        delta,
                        &eids,
                    );
                } else if row < 6 {
                    let i = row - 3;
                    self.node.global.fssd_quick_knobs[i] = step_valid_quick_knob_target(
                        self.node.global.fssd_quick_knobs[i],
                        delta,
                        &eids,
                    );
                } else if row < 9 {
                    let i = row - 6;
                    self.node.custom_lcd.knob_targets[i] = step_valid_quick_knob_target(
                        self.node.custom_lcd.knob_targets[i],
                        delta,
                        &eids,
                    );
                }
            }
            UiPage::SavePrompt => {
                if idx == 0 {
                    self.save_cursor = ((self.save_cursor as i16 + delta as i16).rem_euclid(16)) as u8;
                } else if idx == 1 {
                    let s = ((self.node.active_slot as i32 + delta as i32 - 1).rem_euclid(99) + 1) as u16;
                    self.node.active_slot = s;
                } else {
                    let c = (self.save_cursor as usize).min(15);
                    self.save_name[c] = step_save_char(self.save_name[c], delta);
                }
            }
            UiPage::DrumMenu => {
                match idx {
                    0 => {
                        self.node.drum.style = ((self.node.drum.style as i16 + delta as i16)
                            .rem_euclid(opengp150_core::drums::DRUM_STYLE_COUNT as i16)) as u8;
                    }
                    1 => {
                        let bpm = (self.node.drum.bpm as i32 + delta as i32).clamp(40, 250) as u16;
                        self.node.set_drum_bpm(bpm);
                    }
                    _ => {
                        self.node.drum.volume =
                            (self.node.drum.volume as i32 + delta as i32).clamp(0, 100) as u8;
                    }
                }
            }
            _ => self.apply_para_turn(delta, self.now_ms()),
        }
    }

    fn apply_custom_btn_action(&mut self, btn_idx: usize) {
        let raw_act = self.node.custom_lcd_screen(0).btn_map[btn_idx.min(3)];
        let act = opengp150_core::CustomBtnAction::from_u8(raw_act);
        match act {
            opengp150_core::CustomBtnAction::Auto => match btn_idx {
                0 => {
                    self.page = self.nav.enter_home_from(UiPage::CustomMain);
                    self.dirty_full = true;
                }
                1 => {
                    self.nav.record_enter_overlay(UiPage::CustomMain);
                    self.page = UiPage::BlockParams;
                    self.param_cursor = 0;
                    self.param_scroll = 0;
                    self.clamp_param_menu(false);
                    self.dirty_full = true;
                }
                3 => {
                    self.nav.record_enter_overlay(UiPage::CustomMain);
                    self.page = UiPage::GlobalMenu;
                    self.global_subpage = None;
                    self.global_cursor = 0;
                    self.dirty_full = true;
                }
                _ => {} // BACK stays safely on CustomMain
            },
            opengp150_core::CustomBtnAction::FxGrid2x6
            | opengp150_core::CustomBtnAction::OriginalView => {
                self.page = self.nav.enter_home_from(UiPage::CustomMain);
                self.dirty_full = true;
            }
            opengp150_core::CustomBtnAction::QuickKnobEdit => {
                self.nav.record_enter_overlay(UiPage::CustomMain);
                self.page = UiPage::BlockParams;
                self.param_cursor = 0;
                self.param_scroll = 0;
                self.clamp_param_menu(false);
                self.dirty_full = true;
            }
            opengp150_core::CustomBtnAction::StompDeckFssd => {
                self.node.global.footswitch_mode = 1;
                self.page = UiPage::StompGig;
                self.nav.sync_main_page(self.page);
                self.dirty_full = true;
            }
            opengp150_core::CustomBtnAction::Tuner => {
                self.node.tuner.enabled = true;
                self.tuner_page = 0;
                self.nav.record_enter_tuner(self.page);
                self.dirty_full = true;
            }
            opengp150_core::CustomBtnAction::Looper => {
                self.looper_return_page = self.page;
                self.nav.record_enter_overlay(self.page);
                self.page = UiPage::Looper;
                self.dirty_full = true;
            }
            opengp150_core::CustomBtnAction::GlobalSettings => {
                self.nav.record_enter_overlay(self.page);
                self.page = UiPage::GlobalMenu;
                self.global_subpage = None;
                self.global_cursor = 0;
                self.dirty_full = true;
            }
            opengp150_core::CustomBtnAction::CustomPageNext => {
                self.param_cursor = (self.param_cursor.wrapping_add(3)) % 24;
                self.dirty_full = true;
            }
            opengp150_core::CustomBtnAction::CustomPagePrev => {
                self.param_cursor = (self.param_cursor + 21) % 24;
                self.dirty_full = true;
            }
        }
    }

    fn apply_fs_action(&mut self, action: FsAction, now_ms: u32) {
        match action {
            FsAction::None => {}
            FsAction::TunerToggle => {
                self.node.tuner.enabled = !self.node.tuner.enabled;
                if self.node.tuner.enabled {
                    self.tuner_page = 0;
                    self.nav.record_enter_tuner(self.page);
                    self.node.tuner.note_idx = 4;
                    self.node.tuner.octave = 2;
                    self.node.tuner.cents = 0;
                    self.status_msg = "Tuner ON ([A] Mute/Bypass, [B] Exit)".to_string();
                } else {
                    self.page = self.nav.pop_tuner_return();
                    self.status_msg = "Tuner OFF".to_string();
                }
                self.dirty_full = true;
            }
            FsAction::TunerMuteBypassToggle => {
                self.node.tuner.mode = if self.node.tuner.mode == 2 { 0 } else { 2 };
                self.status_msg = if self.node.tuner.mode == 2 {
                    "Tuner: MUTED".to_string()
                } else {
                    "Tuner: BYPASS".to_string()
                };
            }
            FsAction::TunerExit => {
                self.node.tuner.enabled = false;
                self.page = self.nav.pop_tuner_return();
                self.status_msg = "Tuner Exit".to_string();
                self.dirty_full = true;
            }
            FsAction::CycleQuickMode(_next_mode) => {
                let eff_mode = FootswitchCtrl::next_enabled_mode(
                    self.node.global.footswitch_mode,
                    self.node.global.enabled_fs_modes,
                );
                self.node.global.footswitch_mode = eff_mode;
                self.page = if eff_mode == 1 {
                    UiPage::StompGig
                } else if eff_mode == 4 {
                    UiPage::SetlistDeck
                } else if self.node.global.startup_view == opengp150_core::STARTUP_VIEW_CUSTOM {
                    UiPage::CustomMain
                } else {
                    page_for_fs_mode(eff_mode)
                };
                self.nav.sync_main_page(self.page);
                self.mode_toast_code = eff_mode;
                self.mode_toast_until_ms = now_ms.wrapping_add(MODE_TOAST_MS);
                self.stomp_help_open = false;
                self.param_editing = false;
                self.dirty_full = true;
                self.status_msg = format!(
                    "Mode -> {}",
                    String::from_utf8_lossy(FootswitchCtrl::mode_toast_label(eff_mode))
                );
            }
            FsAction::CycleAllMode => {
                let in_looper = self.page == UiPage::Looper;
                let (m, enter_looper) = FootswitchCtrl::next_cycle_all_mode_filtered(
                    self.node.global.footswitch_mode,
                    in_looper,
                    self.node.global.enabled_fs_modes,
                );
                if enter_looper {
                    self.looper_return_page = self.page;
                    self.nav.record_enter_overlay(self.page);
                    self.page = UiPage::Looper;
                    self.mode_toast_code = 5;
                } else {
                    self.node.global.footswitch_mode = m;
                    self.page = if m == 1 {
                        UiPage::StompGig
                    } else if m == 4 {
                        UiPage::SetlistDeck
                    } else if self.node.global.startup_view == opengp150_core::STARTUP_VIEW_CUSTOM {
                        UiPage::CustomMain
                    } else {
                        page_for_fs_mode(m)
                    };
                    self.nav.sync_main_page(self.page);
                    self.mode_toast_code = m;
                }
                self.mode_toast_until_ms = now_ms.wrapping_add(MODE_TOAST_MS);
                self.stomp_help_open = false;
                self.param_editing = false;
                self.dirty_full = true;
            }
            FsAction::HybridStompSceneToggle => {
                if self.node.midi_cfg.stomps[1].enabled {
                    let _ = self.node.trigger_stomp_slot(1, true, None, now_ms);
                    self.status_msg = "Hybrid: FS B Stomp Toggle".to_string();
                } else {
                    let next = if self.node.active_scenes.active_scene == 0 { 1 } else { 0 };
                    let _ = self.node.select_scene_rt(next);
                    self.status_msg = format!("Hybrid: Scene S{}", next + 1);
                }
                self.dirty_full = true;
            }
            FsAction::TapTempoHit => {
                self.node.apply_tap_tempo(9, now_ms);
                self.status_msg = format!("Tap Tempo -> {} BPM", self.node.dsp.tempo_bpm);
            }
            FsAction::TapTempoTimeout => {
                self.status_msg = "Tap Tempo timeout".to_string();
            }
            FsAction::ToggleLooperPage => {
                if self.page == UiPage::Looper {
                    let ret = self.looper_return_page;
                    self.page = if ret == UiPage::Looper {
                        self.nav.pop_return_screen()
                    } else {
                        ret
                    };
                } else {
                    self.looper_return_page = self.page;
                    self.nav.record_enter_overlay(self.page);
                    self.page = UiPage::Looper;
                    self.mode_toast_code = 5;
                    self.mode_toast_until_ms = now_ms.wrapping_add(MODE_TOAST_MS);
                }
                self.dirty_full = true;
            }
            FsAction::LooperAction(code) => {
                self.node.looper_action(code);
            }
            FsAction::DrumToggle => {
                self.node.drum.enabled = !self.node.drum.enabled;
            }
            FsAction::DrumTap => {
                self.node.apply_drum_tap_tempo(now_ms);
            }
            FsAction::StepPreset(d) => {
                if self.node.global.footswitch_mode == 4 || self.page == UiPage::SetlistDeck {
                    let _ = self.node.step_setlist_song(d as i32);
                } else {
                    self.node.step_preset(d);
                }
                self.clamp_param_menu(false);
                self.preset_dirty = false;
                self.dirty_full = true;
            }
            FsAction::StepScene(d) => {
                let next = (self.node.active_scenes.active_scene + d) % 4;
                let _ = self.node.select_scene_rt(next);
                self.status_msg = format!("Scene S{}", next + 1);
            }
            FsAction::StompPress(idx) => {
                let _ = self.node.trigger_stomp_slot(idx, true, None, now_ms);
            }
            FsAction::StompRelease(idx) => {
                let _ = self.node.trigger_stomp_slot(idx, false, None, now_ms);
            }
        }
    }

    fn save_screenshot(&mut self) {
        let default_name = format!("gp150_emu_{}.png", self.now_ms());
        let path = rfd::FileDialog::new()
            .set_file_name(&default_name)
            .add_filter("PNG Image", &["png"])
            .save_file();
        if let Some(p) = path {
            let (w, h, rgba) = self.fb.to_rgba_scaled(self.scale);
            match write_png_rgba(&p, w, h, &rgba) {
                Ok(()) => self.status_msg = format!("Saved {}", p.display()),
                Err(e) => self.status_msg = format!("Save failed: {e}"),
            }
        }
    }
}

impl eframe::App for EmulatorApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        let now_ms = self.now_ms();
        self.tick_dsp(now_ms);

        let (kb_a, kb_b, kb_ab) = ctx.input(|i| {
            if i.key_pressed(egui::Key::ArrowLeft) {
                self.apply_para_turn(-1, now_ms);
            }
            if i.key_pressed(egui::Key::ArrowRight) {
                self.apply_para_turn(1, now_ms);
            }
            if i.key_pressed(egui::Key::Enter) {
                self.apply_para_push(now_ms);
            }
            if i.key_pressed(egui::Key::Escape) {
                self.apply_back();
            }
            (
                i.key_down(egui::Key::A),
                i.key_down(egui::Key::B),
                i.key_down(egui::Key::Space),
            )
        });

        let sw_a = self.fs_a_down || kb_a || self.fs_ab_down || kb_ab;
        let sw_b = self.fs_b_down || kb_b || self.fs_ab_down || kb_ab;
        let mask = (u8::from(sw_a) * FS_BIT_A) | (u8::from(sw_b) * FS_BIT_B);
        let fctx = match self.page {
            UiPage::StompGig | UiPage::CustomMain => FsContext::StompDeck,
            UiPage::Looper => FsContext::Looper,
            UiPage::DrumMenu => FsContext::Drum,
            _ => FsContext::Normal,
        };
        let act = self.fs_ctrl.update_with_config(
            mask,
            now_ms,
            fctx,
            self.node.tuner.enabled,
            self.node.global.footswitch_mode,
            0,
            self.node.global.fs_ab_hold_mode,
            self.node.global.enabled_fs_modes,
            self.node.global.hybrid_layout,
        );
        self.apply_fs_action(act, now_ms);
        if self.mode_toast_until_ms != 0 && !self.fs_ctrl.mode_toast_active(now_ms) {
            self.mode_toast_until_ms = 0;
        }
        if self.save_banner_until_ms != 0
            && now_ms.wrapping_sub(self.save_banner_until_ms) < 0x8000_0000
        {
            self.save_banner_until_ms = 0;
        }
        if self.node.global.active_song_idx != self.last_song_idx {
            self.last_song_idx = self.node.global.active_song_idx;
            if self.page == UiPage::SetlistDeck {
                self.dirty_full = true;
            }
        }

        let bpm = self.node.dsp.tempo_bpm.clamp(40, 300) as u32;
        let beat_ms = (60_000 / bpm).max(150);
        let blink_on = self.fs_ctrl.tap_tempo_active && (now_ms % beat_ms) < (beat_ms / 3);
        let toast = if self.mode_toast_until_ms != 0 {
            Some(FootswitchCtrl::mode_toast_label(self.mode_toast_code))
        } else {
            None
        };
        let rem_ms = if self.auto_trim_until_ms != 0
            && self.auto_trim_until_ms.wrapping_sub(now_ms) < 0x8000_0000
        {
            self.auto_trim_until_ms.wrapping_sub(now_ms).min(5000) as u16
        } else {
            0
        };

        let rs = EmuRenderState {
            page: self.page,
            selected_block: self.selected_block,
            param_cursor: self.param_cursor,
            param_scroll: self.param_scroll,
            param_editing: self.param_editing,
            global_subpage: self.global_subpage,
            global_cursor: self.global_cursor,
            global_eq_cursor: self.global_eq_cursor,
            exp_cursor: self.exp_cursor,
            drum_cursor: self.drum_cursor,
            exp_pct: self.exp_pct,
            exp2_pct: self.exp2_pct,
            exp_cal_step: self.exp_cal_step,
            exp_cal_target: self.exp_cal_target,
            exp_draft: &self.exp_draft,
            save_banner: self.save_banner_until_ms != 0,
            bt_active: self.bt_active,
            save_name: &self.save_name,
            save_cursor: self.save_cursor,
            meter_level: self.meter_level,
            meter_clip: self.meter_clip,
            preset_dirty: self.preset_dirty,
            gr_db_x10: self.gr_db_x10,
            mode_toast: toast,
            tap_tempo_active: self.fs_ctrl.tap_tempo_active,
            tap_blink_on: blink_on,
            stomp_help_open: self.stomp_help_open,
            help_page: self.help_page,
            auto_trim_rem_ms: rem_ms,
            auto_trim_peak: self.auto_trim_peak,
            auto_trim_live_peak: self.auto_trim_live_peak,
            factory_reset_arm: self.factory_reset_arm,
            cpu_pct: self.cpu_pct,
            dsp_warn: self.dsp_warn,
            full_clear: self.dirty_full,
            tuner_page: self.tuner_page,
        };
        render_node_to_fb(&self.node, &mut self.fb, &mut self.cache, &rs);
        self.dirty_full = false;

        if let Some(ref dir) = self.recording_dir
            && now_ms.wrapping_sub(self.last_rec_ms) >= 66
        {
            self.last_rec_ms = now_ms;
            let (w, h, rgba) = self.fb.to_rgba_scaled(self.scale);
            let fp = dir.join(format!("frame_{:05}.png", self.rec_frame_idx));
            let _ = write_png_rgba(&fp, w, h, &rgba);
            self.rec_frame_idx += 1;
        }

        let (tw, th, rgba) = self.fb.to_rgba_scaled(1);
        let img = egui::ColorImage::from_rgba_unmultiplied([tw, th], &rgba);
        match &mut self.tex {
            Some(t) => t.set(img, egui::TextureOptions::NEAREST),
            None => {
                self.tex = Some(ctx.load_texture(
                    "gp150_emu_lcd",
                    img,
                    egui::TextureOptions::NEAREST,
                ));
            }
        }

        egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(egui::Color32::from_rgb(14, 16, 20)).inner_margin(12.0))
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.heading("OpenGP150 1:1 Hardware Emulator");
                    ui.separator();
                    for s in [1usize, 2, 3] {
                        if ui.selectable_label(self.scale == s, format!("{s}x")).clicked() {
                            self.scale = s;
                        }
                    }
                    ui.separator();
                    ui.toggle_value(&mut self.strum_active, "Strum Input");
                    if ui.button("Save PNG").clicked() {
                        self.save_screenshot();
                    }
                    let rec_lbl = if self.recording_dir.is_some() {
                        format!("Stop Rec ({}f)", self.rec_frame_idx)
                    } else {
                        "Record".to_string()
                    };
                    if ui.button(rec_lbl).clicked() {
                        if self.recording_dir.is_some() {
                            self.recording_dir = None;
                            self.status_msg = format!("Recorded {} frames", self.rec_frame_idx);
                        } else if let Some(dir) = rfd::FileDialog::new().pick_folder() {
                            self.rec_frame_idx = 0;
                            self.last_rec_ms = 0;
                            self.recording_dir = Some(dir);
                        }
                    }
                });
                ui.add_space(6.0);
                if let Some(ref tex) = self.tex {
                    let sz = egui::vec2(
                        LCD_WIDTH as f32 * self.scale as f32,
                        LCD_HEIGHT as f32 * self.scale as f32,
                    );
                    egui::Frame::new()
                        .stroke(egui::Stroke::new(2.0_f32, egui::Color32::from_rgb(48, 54, 66)))
                        .fill(egui::Color32::BLACK)
                        .inner_margin(4.0)
                        .show(ui, |ui| {
                            ui.image((tex.id(), sz));
                        });
                }
                ui.add_space(6.0);
                ui.horizontal_wrapped(|ui| {
                    if ui.button("HOME").clicked() {
                        self.nav.set_main_view(UiPage::Home);
                        self.page = UiPage::Home;
                        self.dirty_full = true;
                    }
                    if ui.button("STOMP").clicked() {
                        self.nav.set_main_view(UiPage::StompGig);
                        self.page = UiPage::StompGig;
                        self.dirty_full = true;
                    }
                    if ui.button("CHAIN").clicked() {
                        self.nav.record_enter_overlay(self.page);
                        self.page = UiPage::EditChain;
                        self.param_editing = false;
                        self.dirty_full = true;
                    }
                    if ui.button("EDIT").clicked() {
                        if self.page == UiPage::ExpMenu && self.exp_cal_step != 0 {
                            self.apply_para_push(now_ms);
                        } else if self.page == UiPage::GlobalMenu && self.global_subpage.is_none() {
                            self.apply_para_push(now_ms);
                        } else if self.page == UiPage::CustomMain {
                            self.apply_custom_btn_action(0); // btn_map[0] = EDIT
                        } else if self.page == UiPage::StompGig {
                            self.page = self.nav.enter_home_from(self.page);
                            self.dirty_full = true;
                        } else {
                            self.nav.record_enter_overlay(self.page);
                            self.page = UiPage::BlockParams;
                            self.clamp_param_menu(false);
                            self.dirty_full = true;
                        }
                    }
                    if ui.button("GLOBAL").clicked() {
                        if self.page == UiPage::CustomMain {
                            self.apply_custom_btn_action(3); // btn_map[3] = GLOBAL
                        } else if matches!(
                            self.page,
                            UiPage::GlobalMenu
                                | UiPage::GlobalEqMenu
                                | UiPage::QuickKnobMenu
                                | UiPage::ExpMenu
                                | UiPage::AutoTrimWizard
                                | UiPage::HelpGuide
                        ) {
                            self.auto_trim_until_ms = 0;
                            self.page = self.nav.pop_return_screen();
                            self.global_subpage = None;
                        } else {
                            self.nav.record_enter_overlay(self.page);
                            self.page = UiPage::GlobalMenu;
                            self.global_subpage = None;
                            self.global_cursor = 0;
                        }
                        self.param_editing = false;
                        self.factory_reset_arm = false;
                        self.dirty_full = true;
                    }
                    if ui.button("DRUM").clicked() {
                        self.nav.record_enter_overlay(self.page);
                        self.page = UiPage::DrumMenu;
                        self.param_editing = false;
                        self.dirty_full = true;
                    }
                    if ui.button("LOOPER").clicked() {
                        self.nav.record_enter_overlay(self.page);
                        self.page = UiPage::Looper;
                        self.dirty_full = true;
                    }
                    if ui.button("SETLIST").clicked() {
                        self.nav.record_enter_overlay(self.page);
                        self.node.global.footswitch_mode = 4;
                        self.page = UiPage::SetlistDeck;
                        self.dirty_full = true;
                    }
                    if ui.button("SAVE").clicked() {
                        if self.page == UiPage::ExpMenu && self.exp_cal_step != 0 {
                            self.apply_para_push(now_ms);
                        } else if self.page == UiPage::SavePrompt {
                            commit_edited_preset_name(&self.save_name, &mut self.node.active_preset[0x2c..0x3c]);
                            self.node.save_active_to_bank();
                            self.preset_dirty = false;
                            self.save_banner_until_ms = now_ms.wrapping_add(1200);
                            self.page = self.save_prev_page;
                        } else {
                            self.save_prev_page = self.page;
                            self.save_name = copy_preset_name_for_edit(&self.node.active_preset[0x2c..0x3c]);
                            self.save_cursor = 0;
                            self.page = UiPage::SavePrompt;
                        }
                        self.dirty_full = true;
                    }
                    if ui.button("BACK").clicked() {
                        self.apply_back();
                    }
                });
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    ui.label("PARA:");
                    if ui.button("◀").clicked() {
                        self.apply_para_turn(-1, now_ms);
                    }
                    if ui.button("●").clicked() {
                        self.apply_para_push(now_ms);
                    }
                    if ui.button("▶").clicked() {
                        self.apply_para_turn(1, now_ms);
                    }
                    ui.separator();
                    ui.label("K1");
                    if ui.button("-##k1").clicked() { self.apply_knob(0, -1); }
                    if ui.button("+##k1").clicked() { self.apply_knob(0, 1); }
                    ui.label("K2");
                    if ui.button("-##k2").clicked() { self.apply_knob(1, -1); }
                    if ui.button("+##k2").clicked() { self.apply_knob(1, 1); }
                    ui.label("K3");
                    if ui.button("-##k3").clicked() { self.apply_knob(2, -1); }
                    if ui.button("+##k3").clicked() { self.apply_knob(2, 1); }
                });
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    let sc_idx = self.node.active_scenes.active_scene.min(3) as usize;
                    let sc_code = self.node.global.scene_led_colors[sc_idx];
                    let a_col = if blink_on {
                        egui::Color32::from_rgb(232, 197, 71)
                    } else if sw_a {
                        let c = self.node.midi_cfg.stomps[0].led_color;
                        if c > 0 { emu_fs_led_rgb(c) } else { egui::Color32::from_rgb(67, 209, 88) }
                    } else if sc_code > 0 {
                        emu_fs_led_rgb(sc_code)
                    } else {
                        egui::Color32::from_rgb(42, 48, 58)
                    };
                    let b_col = if sw_b {
                        let c = self.node.midi_cfg.stomps[1].led_color;
                        if c > 0 { emu_fs_led_rgb(c) } else { egui::Color32::from_rgb(41, 182, 246) }
                    } else if sc_code > 0 {
                        emu_fs_led_rgb(sc_code)
                    } else {
                        egui::Color32::from_rgb(42, 48, 58)
                    };
                    let r_a = ui.add(egui::Button::new("  FS A  ").fill(a_col).min_size(egui::vec2(96.0, 40.0)));
                    self.fs_a_down = r_a.is_pointer_button_down_on();
                    let r_b = ui.add(egui::Button::new("  FS B  ").fill(b_col).min_size(egui::vec2(96.0, 40.0)));
                    self.fs_b_down = r_b.is_pointer_button_down_on();
                    let r_ab = ui.add(egui::Button::new("FS A+B").min_size(egui::vec2(84.0, 40.0)));
                    self.fs_ab_down = r_ab.is_pointer_button_down_on();
                    ui.separator();
                    ui.label("EXP");
                    if ui.add(egui::Slider::new(&mut self.exp_pct, 0..=100)).changed() {
                        self.node.apply_exp_pedal(0, self.exp_pct);
                    }
                    let toe_lbl = if self.node.exp1_b_active { "Toe: 1-B" } else { "Toe: 1-A" };
                    if ui.button(toe_lbl).clicked() {
                        let _ = self.node.toggle_exp1_ab();
                        self.dirty_full = true;
                    }
                });
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    ui.label("MIDI:");
                    if ui.button("CC#61 Tuner").clicked() {
                        let _ = self.node.process_midi_message(
                            MidiTransport::Usb,
                            MidiMessage::ControlChange { ch: 0, cc: 61, val: 127 },
                            now_ms,
                        );
                    }
                    if ui.button("CC#75 Tap").clicked() {
                        let _ = self.node.process_midi_message(
                            MidiTransport::Usb,
                            MidiMessage::ControlChange { ch: 0, cc: 75, val: 127 },
                            now_ms,
                        );
                    }
                    if ui.button("CC#48 NR").clicked() {
                        let cur = self.node.dsp.slots[5].enabled;
                        let _ = self.node.process_midi_message(
                            MidiTransport::Usb,
                            MidiMessage::ControlChange { ch: 0, cc: 48, val: if cur { 0 } else { 127 } },
                            now_ms,
                        );
                    }
                    for s in 0..4u8 {
                        if ui.button(format!("S{}", s + 1)).clicked() {
                            let _ = self.node.process_midi_message(
                                MidiTransport::Usb,
                                MidiMessage::ControlChange { ch: 0, cc: 69, val: s },
                                now_ms,
                            );
                        }
                    }
                });
                ui.add_space(4.0);
                ui.colored_label(egui::Color32::from_rgb(156, 163, 175), &self.status_msg);
            });
        ctx.request_repaint_after(std::time::Duration::from_millis(33));
    }
}

/// Maps an OpenGP150 FS LED color ID (`0..=7`) to its 74HC595 active-high bitmask
/// (`FS A`: `R=1<<0, G=1<<1, B=1<<2`, `White=0x07`; `FS B`: `R=1<<3, G=1<<4, B=1<<5`, `White=0x38`).
pub fn emu_fs_led_bitmask(fs_idx: u8, color_id: u8) -> u8 {
    let shift = if fs_idx == 0 { 0 } else { 3 };
    let rgb = match color_id {
        opengp150_core::FS_LED_RED => 0b001,
        opengp150_core::FS_LED_GREEN => 0b010,
        opengp150_core::FS_LED_AMBER => 0b011,
        opengp150_core::FS_LED_BLUE => 0b100,
        opengp150_core::FS_LED_MAGENTA => 0b101,
        opengp150_core::FS_LED_CYAN => 0b110,
        opengp150_core::FS_LED_WHITE => 0b111,
        _ => 0,
    };
    rgb << shift
}

/// Maps an OpenGP150 FS LED color ID (`0..=7`, including `7 = White`) to an emulator RGB color.
pub fn emu_fs_led_rgb(code: u8) -> egui::Color32 {
    match code {
        opengp150_core::FS_LED_RED => egui::Color32::from_rgb(229, 57, 53),
        opengp150_core::FS_LED_GREEN => egui::Color32::from_rgb(67, 209, 88),
        opengp150_core::FS_LED_AMBER => egui::Color32::from_rgb(242, 169, 59),
        opengp150_core::FS_LED_BLUE => egui::Color32::from_rgb(41, 182, 246),
        opengp150_core::FS_LED_MAGENTA => egui::Color32::from_rgb(236, 64, 122),
        opengp150_core::FS_LED_CYAN => egui::Color32::from_rgb(38, 198, 218),
        opengp150_core::FS_LED_WHITE => egui::Color32::from_rgb(245, 248, 255),
        _ => egui::Color32::from_rgb(42, 48, 58),
    }
}

/// Headless verification helper asserting 1:1 emulator FSSD <-> Home Rig View navigation parity.
pub fn verify_emulator_fssd_home_navigation() {
    let mut app = EmulatorApp::new();
    // Default new-user startup_view is STARTUP_VIEW_SIMPLIFIED -> boots to StompGig (FSSD).
    assert_eq!(app.page, UiPage::StompGig);

    // BACK while already on FSSD stays on FSSD (never jumps to Home).
    app.apply_back();
    assert_eq!(app.page, UiPage::StompGig);

    // PARA turn on FSSD switches presets directly without touching selected_block.
    let orig_slot = app.node.active_slot;
    let orig_block = app.selected_block;
    app.apply_para_turn(1, 100);
    assert_ne!(app.node.active_slot, orig_slot);
    assert_eq!(app.selected_block, orig_block);
    assert_eq!(app.page, UiPage::StompGig);

    // PARA press from FSSD enters Home Rig View; nested PARA enters BlockParams;
    // BACK steps BlockParams -> Home -> FSSD cleanly.
    app.apply_para_push(200);
    assert_eq!(app.page, UiPage::Home);
    app.apply_para_push(300);
    assert_eq!(app.page, UiPage::BlockParams);
    app.apply_back();
    assert_eq!(app.page, UiPage::Home);
    app.apply_back();
    assert_eq!(app.page, UiPage::StompGig);

    // Entering Stomp Mode via CycleQuickMode(1) even from Rig View default still allows
    // FSSD -> PARA -> Home -> BACK -> FSSD and BACK on FSSD stays on FSSD.
    app.node.global.startup_view = opengp150_core::STARTUP_VIEW_RIG_VIEW;
    app.node.global.footswitch_mode = 0;
    app.nav = LcdNavState::new(opengp150_core::STARTUP_VIEW_RIG_VIEW);
    app.page = UiPage::Home;
    app.apply_fs_action(FsAction::CycleQuickMode(1), 400);
    assert_eq!(app.page, UiPage::StompGig);
    app.apply_back();
    assert_eq!(app.page, UiPage::StompGig);
    app.apply_para_push(500);
    assert_eq!(app.page, UiPage::Home);
    app.apply_back();
    assert_eq!(app.page, UiPage::StompGig);

    // Tuner in FSSD stays/returns to FSSD on TunerExit and on BACK.
    app.apply_fs_action(FsAction::TunerToggle, 600);
    assert!(app.node.tuner.enabled);
    assert_eq!(app.page, UiPage::StompGig);
    app.apply_fs_action(FsAction::TunerExit, 700);
    assert!(!app.node.tuner.enabled);
    assert_eq!(app.page, UiPage::StompGig);

    app.apply_fs_action(FsAction::TunerToggle, 800);
    assert!(app.node.tuner.enabled);
    app.apply_back();
    assert!(!app.node.tuner.enabled);
    assert_eq!(app.page, UiPage::StompGig);
}

/// Headless regression helper verifying all QoL encoder, knob, and navigation flows in `EmulatorApp`.
pub fn verify_emulator_qol_navigation() {
    let mut app = EmulatorApp::new();

    // 1. BlockParams K1/K2/K3 map 1:1 to visible page knobs (Page 1 and Page 2), not all to param_cursor.
    app.node.global.startup_view = opengp150_core::STARTUP_VIEW_SIMPLIFIED;
    app.node.global.footswitch_mode = 0;
    app.page = UiPage::BlockParams;
    app.selected_block = 4; // AMP
    app.param_cursor = 0;
    let p0_before = app.node.dsp.slots[4].params[0];
    let p1_before = app.node.dsp.slots[4].params[1];
    let p2_before = app.node.dsp.slots[4].params[2];
    app.apply_knob(1, 2); // K2 -> param 1 (Master)
    assert_eq!(app.node.dsp.slots[4].params[0], p0_before, "K2 must not edit param 0");
    assert_ne!(app.node.dsp.slots[4].params[1], p1_before, "K2 must edit param 1");
    app.apply_knob(2, 2); // K3 -> param 2 (Bass)
    assert_ne!(app.node.dsp.slots[4].params[2], p2_before, "K3 must edit param 2");

    // Page 2 (param_cursor = 3 -> Middle/Treble/Presence)
    app.param_cursor = 3;
    let p4_before = app.node.dsp.slots[4].params[4];
    app.apply_knob(1, 2); // K2 on Page 2 -> desc 4
    assert_ne!(app.node.dsp.slots[4].params[4], p4_before, "K2 on Page 2 must edit desc 4");

    // 2. GlobalMenu sub-page K1/K2/K3 adjust badged settings directly (AUDIO K1 = Output Vol).
    app.page = UiPage::GlobalMenu;
    app.global_subpage = Some(0);
    app.global_cursor = 0;
    let vol_before = app.node.global.output_vol;
    app.apply_knob(0, 1);
    assert_ne!(app.node.global.output_vol, vol_before, "AUDIO K1 must adjust output_vol");

    // SYSTEM Def View (item 32): cycles Simplified (1) -> Original (0) -> Custom (2) -> Simplified (1).
    app.node.global.footswitch_mode = 0;
    app.node.global.startup_view = opengp150_core::STARTUP_VIEW_SIMPLIFIED;
    app.global_subpage = Some(5);
    app.global_cursor = 1; // item 32 = Def View
    app.apply_para_push(100);
    assert_eq!(app.node.global.startup_view, opengp150_core::STARTUP_VIEW_RIG_VIEW);
    assert_eq!(app.nav.main_view, UiPage::Home);
    app.apply_para_push(110);
    assert_eq!(app.node.global.startup_view, opengp150_core::STARTUP_VIEW_CUSTOM);
    assert_eq!(app.nav.main_view, UiPage::CustomMain);
    app.apply_para_push(120);
    assert_eq!(app.node.global.startup_view, opengp150_core::STARTUP_VIEW_SIMPLIFIED);
    assert_eq!(
        app.nav.main_view,
        LcdNavState::new_for_boot(app.node.global.startup_view, app.node.global.footswitch_mode).main_view
    );

    // 3. Looper K1/K2/K3 adjust Route, Level, Feedback matching LCD hint.
    app.page = UiPage::Looper;
    let post_before = app.node.looper.post_fx;
    let lvl_before = app.node.looper.level_pct;
    let fb_before = app.node.looper.feedback_pct;
    app.apply_knob(0, 1);
    app.apply_knob(1, -5);
    app.apply_knob(2, -5);
    assert_ne!(app.node.looper.post_fx, post_before, "Looper K1 must toggle Route");
    assert_ne!(app.node.looper.level_pct, lvl_before, "Looper K2 must adjust Level");
    assert_ne!(app.node.looper.feedback_pct, fb_before, "Looper K3 must adjust Feedback");

    // 4. ExpMenu BACK during calibration cancels exp_cal_step instead of exiting stuck.
    app.page = UiPage::ExpMenu;
    app.exp_cal_step = 1;
    app.apply_back();
    assert_eq!(app.exp_cal_step, 0, "BACK during EXP cal must reset exp_cal_step=0");
    assert_eq!(app.page, UiPage::ExpMenu, "BACK during EXP cal must stay on ExpMenu");

    // 5. AutoTrimWizard BACK and PARA push both return cleanly to GlobalMenu CALIB subpage.
    app.page = UiPage::AutoTrimWizard;
    app.auto_trim_until_ms = 5000;
    app.apply_back();
    assert_eq!(app.page, UiPage::GlobalMenu);
    assert_eq!(app.global_subpage, Some(1));
    assert_eq!(app.auto_trim_until_ms, 0);

    app.page = UiPage::AutoTrimWizard;
    app.auto_trim_peak = 0.5;
    app.apply_para_push(200);
    assert_eq!(app.page, UiPage::GlobalMenu);
    assert_eq!(app.global_subpage, Some(1));

    // 6. SetlistDeck -> PARA push -> Home -> BACK -> SetlistDeck roundtrip.
    app.node.global.footswitch_mode = 4;
    app.nav.sync_main_page(UiPage::SetlistDeck);
    app.page = UiPage::SetlistDeck;
    app.apply_para_push(300);
    assert_eq!(app.page, UiPage::Home);
    app.apply_back();
    assert_eq!(app.page, UiPage::SetlistDeck);

    // 7. CustomMain preserved across CycleQuickMode when startup_view == STARTUP_VIEW_CUSTOM.
    app.node.global.startup_view = opengp150_core::STARTUP_VIEW_CUSTOM;
    app.node.global.footswitch_mode = 1;
    app.page = UiPage::StompGig;
    app.apply_fs_action(FsAction::CycleQuickMode(0), 400);
    assert_eq!(app.page, UiPage::CustomMain, "CycleQuickMode to Preset mode must keep CustomMain");

    // 8. Tuner Page 1 <-> Page 2 toggle via PARA turn & push.
    app.apply_fs_action(FsAction::TunerToggle, 500);
    assert!(app.node.tuner.enabled);
    assert_eq!(app.tuner_page, 0);
    app.apply_para_turn(1, 510);
    assert_eq!(app.tuner_page, 1);
    app.apply_para_push(520);
    assert_eq!(app.tuner_page, 0);
    app.apply_back();
    assert!(!app.node.tuner.enabled);
}

/// Regression helper verifying Wave 1 (`v0.6.2-hotfix.1`) FS A+B hold modes, Custom button mapping,
/// and `A+B Hold` Global Settings item 34 in `EmulatorApp`.
pub fn verify_emulator_wave1_v062() {
    let mut app = EmulatorApp::new();

    // 1. Direct Looper (fs_ab_hold_mode = 0) enters & returns to exact originating mode incl. SetlistDeck.
    app.node.global.fs_ab_hold_mode = opengp150_core::FS_AB_HOLD_DIRECT_LOOPER;
    for origin in [UiPage::StompGig, UiPage::SetlistDeck, UiPage::CustomMain, UiPage::Home] {
        app.page = origin;
        app.apply_fs_action(FsAction::ToggleLooperPage, 100);
        assert_eq!(app.page, UiPage::Looper, "Direct Looper must enter Looper from {origin:?}");
        app.apply_fs_action(FsAction::ToggleLooperPage, 200);
        assert_eq!(app.page, origin, "Direct Looper must exit back to exact origin {origin:?}");
    }

    // 2. Cycle Modes wraps all enabled modes + Looper cleanly (default 0x1F and 3-mode 0b00111).
    app.node.global.fs_ab_hold_mode = opengp150_core::FS_AB_HOLD_CYCLE_MODES;
    app.node.global.startup_view = opengp150_core::STARTUP_VIEW_SIMPLIFIED;
    app.node.global.enabled_fs_modes = opengp150_core::DEFAULT_ENABLED_FS_MODES;
    app.node.global.footswitch_mode = 1;
    app.page = UiPage::StompGig;
    app.apply_fs_action(FsAction::CycleAllMode, 300);
    assert_eq!(app.node.global.footswitch_mode, 2, "Stomp -> Scene");
    app.apply_fs_action(FsAction::CycleAllMode, 400);
    assert_eq!(app.node.global.footswitch_mode, 0, "Scene -> Preset");
    app.apply_fs_action(FsAction::CycleAllMode, 500);
    assert_eq!(app.node.global.footswitch_mode, 3, "Preset -> Hybrid");
    app.apply_fs_action(FsAction::CycleAllMode, 550);
    assert_eq!(app.node.global.footswitch_mode, 4, "Hybrid -> Setlist");
    assert_eq!(app.page, UiPage::SetlistDeck, "Setlist mode opens SetlistDeck");
    app.apply_fs_action(FsAction::CycleAllMode, 580);
    assert_eq!(app.page, UiPage::Looper, "Setlist -> Looper");
    app.apply_fs_action(FsAction::CycleAllMode, 600);
    assert_eq!(app.node.global.footswitch_mode, 1, "Looper -> Stomp");
    assert_eq!(app.page, UiPage::StompGig, "Cycle must exit Looper back to StompGig");

    app.node.global.enabled_fs_modes = 0b00111; // Preset | Stomp | Scene
    app.node.global.footswitch_mode = 1;
    app.page = UiPage::StompGig;
    app.apply_fs_action(FsAction::CycleAllMode, 620);
    assert_eq!(app.node.global.footswitch_mode, 2, "0b00111: Stomp -> Scene");
    app.apply_fs_action(FsAction::CycleAllMode, 640);
    assert_eq!(app.node.global.footswitch_mode, 0, "0b00111: Scene -> Preset");
    app.apply_fs_action(FsAction::CycleAllMode, 660);
    assert_eq!(app.page, UiPage::Looper, "0b00111: Preset -> Looper");
    app.apply_fs_action(FsAction::CycleAllMode, 680);
    assert_eq!(app.node.global.footswitch_mode, 1, "0b00111: Looper -> Stomp");
    assert_eq!(app.page, UiPage::StompGig, "0b00111: Cycle must exit Looper back to StompGig");
    app.node.global.enabled_fs_modes = opengp150_core::DEFAULT_ENABLED_FS_MODES;

    // 3. Custom mode btn_map dispatches [EDIT, PARA_PRESS, BACK, GLOBAL] with safe BACK escape.
    app.node.global.startup_view = opengp150_core::STARTUP_VIEW_CUSTOM;
    let mut layout = opengp150_core::CustomLcdLayout::default_for_screen(0);
    layout.btn_map = [
        opengp150_core::CustomBtnAction::Looper as u8,
        opengp150_core::CustomBtnAction::Tuner as u8,
        opengp150_core::CustomBtnAction::Auto as u8,
        opengp150_core::CustomBtnAction::GlobalSettings as u8,
    ];
    app.node.set_custom_lcd_screen(0, layout);
    app.page = UiPage::CustomMain;
    app.apply_custom_btn_action(0); // EDIT -> Looper
    assert_eq!(app.page, UiPage::Looper);
    app.apply_back();
    assert_eq!(app.page, UiPage::CustomMain, "BACK inside overlay must escape to CustomMain");
    app.apply_custom_btn_action(1); // PARA -> Tuner
    assert!(app.node.tuner.enabled);
    app.apply_back();
    assert!(!app.node.tuner.enabled);
    assert_eq!(app.page, UiPage::CustomMain);
    app.apply_custom_btn_action(2); // BACK = Auto stays safely on CustomMain
    assert_eq!(app.page, UiPage::CustomMain);
    app.apply_custom_btn_action(3); // GLOBAL -> GlobalMenu
    assert_eq!(app.page, UiPage::GlobalMenu);
    app.apply_back();
    assert_eq!(app.page, UiPage::CustomMain);

    // 4. Global Settings item 34 toggles fs_ab_hold_mode cleanly.
    assert!(adjust_global_item(&mut app.node, 34, 1));
    assert_eq!(app.node.global.fs_ab_hold_mode, opengp150_core::FS_AB_HOLD_DIRECT_LOOPER);
    assert!(adjust_global_item(&mut app.node, 34, 1));
    assert_eq!(app.node.global.fs_ab_hold_mode, opengp150_core::FS_AB_HOLD_CYCLE_MODES);
}

/// Regression helper verifying `v0.6.2-hotfix.2`: Simplified rotary `BLOCK EDIT` keeps
/// `PARA` turn = Model/Slot in-place and `PARA` push = next page, and `EXP1` supports 3-step
/// Heel / Normal Toe / Hard-Press calibration + direct `Toe Cal` row `16`.
pub fn verify_emulator_v062_hotfix2() {
    let mut app = Box::new(EmulatorApp::new());
    app.node.global.startup_view = opengp150_core::STARTUP_VIEW_SIMPLIFIED;

    // 1. Simplified DST BlockParams: turning PARA changes model without jumping off Page 1;
    // pressing PARA cycles pages (0 -> 3 -> 0).
    let dst_slot = 2usize;
    app.node.set_slot_effect_id(dst_slot, opengp150_core::effect_id_for_model(2, 0)); // Green Screamer
    app.selected_block = dst_slot as u8;
    app.page = UiPage::BlockParams;
    app.param_cursor = 0;
    app.param_editing = false;
    let eid0 = app.node.dsp.slots[dst_slot].effect_id;
    app.apply_para_turn(1, 100);
    let eid1 = app.node.dsp.slots[dst_slot].effect_id;
    assert_ne!(eid0, eid1, "PARA turn in Simplified BlockParams must switch model");
    assert_eq!(app.param_cursor, 0, "PARA turn must keep user on Page 1 (cursor 0)");
    assert!(!app.param_editing, "PARA turn must not enter param_editing");
    app.apply_para_turn(1, 120);
    let eid2 = app.node.dsp.slots[dst_slot].effect_id;
    assert_ne!(eid1, eid2, "Second PARA turn must switch model again");
    assert_eq!(app.param_cursor, 0, "Cursor must stay on Page 1 across varying param counts");
    app.apply_para_push(140);
    assert_eq!(app.param_cursor, 3, "PARA push must advance to Page 2 (cursor 3)");
    assert!(!app.param_editing, "PARA push in Simplified rotary edit must not toggle param_editing");

    // 2. Simplified NAM BlockParams: PARA turn steps NAM Slot while staying on Page 1.
    let nam_slot = 3usize;
    app.node.set_slot_effect_id(nam_slot, opengp150_core::effect_id_for_model(3, 0));
    app.node.dsp.slots[nam_slot].params[opengp150_core::NAM_SLOT_PARAM_IDX] = 1.0;
    app.selected_block = nam_slot as u8;
    app.param_cursor = 0;
    let s0 = app.node.dsp.slots[nam_slot].params[opengp150_core::NAM_SLOT_PARAM_IDX] as i32;
    app.apply_para_turn(1, 160);
    let s1 = app.node.dsp.slots[nam_slot].params[opengp150_core::NAM_SLOT_PARAM_IDX] as i32;
    assert_ne!(s0, s1, "PARA turn on NAM must change NAM Slot from Page 1");
    assert_eq!(app.param_cursor, 0, "NAM PARA turn must stay on Page 1");

    // 3. Original view preserves classic cursor-scroll + PARA push edit toggle.
    app.node.global.startup_view = opengp150_core::STARTUP_VIEW_RIG_VIEW;
    app.selected_block = dst_slot as u8;
    app.param_cursor = 0;
    app.param_editing = false;
    let eid_orig = app.node.dsp.slots[dst_slot].effect_id;
    app.apply_para_turn(1, 180);
    assert_eq!(app.node.dsp.slots[dst_slot].effect_id, eid_orig, "Original PARA turn must not change model");
    assert_eq!(app.param_cursor, 1, "Original PARA turn must move row cursor");
    app.apply_para_push(200);
    assert!(app.param_editing, "Original PARA push must toggle param_editing");

    // 4. EXP1 3-step calibration (Heel -> Normal Toe -> Hard Press) + direct Toe Cal row 16.
    app.page = UiPage::ExpMenu;
    app.exp_cursor = 6; // EXP1 Cal
    app.exp_cal_step = 0;
    app.apply_para_push(220);
    assert_eq!(app.exp_cal_target, 0);
    assert_eq!(app.exp_cal_step, 1);
    app.exp_pct = 2; // Heel (~81 raw)
    app.apply_para_push(240);
    assert_eq!(app.exp_cal_step, 2);
    let heel = app.node.global.exp_cal_min;
    app.exp_pct = 95; // Normal toe (~3890 raw)
    app.apply_para_push(260);
    assert_eq!(app.exp_cal_step, 3, "EXP1 cal must advance to Step 3 Hard Press");
    assert!(app.node.global.exp_cal_max > heel + 100);
    app.exp_pct = 99; // Hard press (~4054 raw)
    app.apply_para_push(280);
    assert_eq!(app.exp_cal_step, 0, "EXP1 Step 3 must finish calibration");
    assert!(app.node.global.exp1_toe_cal_raw > app.node.global.exp_cal_max);

    // Direct Toe Cal shortcut (row 16) enters Step 3 immediately.
    app.exp_cursor = 16;
    app.apply_para_push(300);
    assert_eq!(app.exp_cal_target, 0);
    assert_eq!(app.exp_cal_step, 3);
    app.apply_back();
    assert_eq!(app.exp_cal_step, 0);
    assert_eq!(app.page, UiPage::ExpMenu);
}

/// Opens the interactive 1:1 GP-150 Hardware Emulator window.
pub fn run_emulator_gui() -> Result<(), String> {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([740.0, 740.0])
            .with_min_inner_size([440.0, 440.0]),
        ..Default::default()
    };
    eframe::run_native(
        "OpenGP150 1:1 Hardware Emulator",
        options,
        Box::new(|_cc| Ok(Box::new(EmulatorApp::new()))),
    )
    .map_err(|e| format!("Emulator window error: {e}"))
}
