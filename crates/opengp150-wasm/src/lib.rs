// SPDX-License-Identifier: GPL-3.0-only
// OpenGP150-WASM — Real compiled Rust-to-WASM OpenGP150 firmware UI & DSP simulator.
// Instantiates the actual `opengp150_core::fw_node::FwNode`, `DspEngine`, and `lcd_ui`
// 320x240 RGB565 renderer, exporting an RGBA8888 framebuffer via linear memory with zero JS deps.

use core::f32::consts::TAU;
use std::alloc::{Layout, handle_alloc_error};

use opengp150_core::ext_host::{CONTROL_COUNT, Control, HostView, Notice};
use opengp150_core::fs_ctrl::{FootswitchCtrl, MODE_TOAST_MS};
use opengp150_core::fw_node::{ExpMenuDraft, FwNode};
use opengp150_core::lcd_ui::{
    DRUM_MENU_ITEMS, EXP_MENU_ITEMS, GLOBAL_CATEGORY_COUNT, GLOBAL_EQ_MENU_ITEMS,
    HELP_GUIDE_PAGES, LCD_HEIGHT, LCD_WIDTH, LcdNavState, LcdSink, LcdUiState, UiPage,
    UiRenderCache, global_category_items, global_subpage_item_idx, render_ui_frame,
};
use opengp150_core::looper::{LOOPER_MAX_SAMPLES, LooperState};
use opengp150_core::{
    BLOCK_COUNT, CAT_USB_FX_LOOP, SetlistBank, USB_MODE_FX_LOOP, effect_category_from_id,
    effect_id_for_model, effect_param_descs, is_amp_mix_effect,
};

const FB_PIXELS: usize = (LCD_WIDTH as usize) * (LCD_HEIGHT as usize);
const RGBA_LEN: usize = FB_PIXELS * 4;

const SAVE_CHARSET: &[u8] =
    b" ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_+/!.";

const EXT_HOST_MODELS: [&[u8]; 6] = [
    b"Brit 800 Studio.nam ",
    b"Dual Tread Ch3.nam  ",
    b"US Clean Combo.nam  ",
    b"Boutique Crunch.nam ",
    b"Modern Lead A2.nam  ",
    b"Bass SVT Stack.nam  ",
];

struct WasmFb {
    rgb565: [u16; FB_PIXELS],
    rgba8888: [u8; RGBA_LEN],
}

impl WasmFb {
    fn new_boxed() -> Box<Self> {
        unsafe {
            let layout = Layout::new::<Self>();
            let ptr = std::alloc::alloc_zeroed(layout) as *mut Self;
            if ptr.is_null() {
                handle_alloc_error(layout);
            }
            Box::from_raw(ptr)
        }
    }

    fn convert_to_rgba(&mut self) {
        for (i, &p) in self.rgb565.iter().enumerate() {
            let r5 = (p >> 11) & 0x1F;
            let g6 = (p >> 5) & 0x3F;
            let b5 = p & 0x1F;
            let o = i * 4;
            self.rgba8888[o] = ((r5 << 3) | (r5 >> 2)) as u8;
            self.rgba8888[o + 1] = ((g6 << 2) | (g6 >> 4)) as u8;
            self.rgba8888[o + 2] = ((b5 << 3) | (b5 >> 2)) as u8;
            self.rgba8888[o + 3] = 255;
        }
    }
}

impl LcdSink for WasmFb {
    fn fill_solid(&mut self, x0: u16, y0: u16, x1: u16, y1: u16, color: u16) {
        let w = LCD_WIDTH as usize;
        let max_x = (x1 as usize).min(w - 1);
        let max_y = (y1 as usize).min(LCD_HEIGHT as usize - 1);
        let min_x = (x0 as usize).min(max_x);
        let min_y = (y0 as usize).min(max_y);
        for y in min_y..=max_y {
            let row = y * w;
            for x in min_x..=max_x {
                self.rgb565[row + x] = color;
            }
        }
    }
}

struct SimState {
    node: Box<FwNode>,
    fb: Box<WasmFb>,
    cache: Box<UiRenderCache>,
    exp_draft: ExpMenuDraft,
    now_ms: u32,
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
    mode_toast_until_ms: u32,
    mode_toast_code: u8,
    tap_tempo_until_ms: u32,
    stomp_help_open: bool,
    help_page: u8,
    factory_reset_arm: bool,
    auto_trim_until_ms: u32,
    auto_trim_peak: f32,
    auto_trim_live_peak: f32,
    last_auto_trim_bucket: u16,
    // Plucked guitar synth state fed into real DspEngine::process_stereo_block
    strum_env: f32,
    strum_phase: f32,
    strum_age_s: f32,
    strum_note_idx: u8,
    strum_octave: i8,
    strum_freq_hz: f32,
    strum_cents_drift: f32,
    // USB FX Loop co-host simulation state
    usb_loop_saved_slot: Option<(usize, u32, bool, u8)>,
    ext_host: HostView,
    ext_host_cursor: u8,
    dirty_full: bool,
}

static mut SIM: Option<Box<SimState>> = None;

fn apply_web_welcome_preset(node: &mut FwNode) {
    node.active_preset[0x2c..0x3c].fill(0);
    let label = b"Welcome";
    node.active_preset[0x2c..0x2c + label.len()].copy_from_slice(label);
    let active_copy = node.active_preset;
    node.bank_presets_mut()[0] = active_copy;
    node.sync_dsp_from_active();
    node.mark_preset_saved();
}

fn box_fw_node() -> Box<FwNode> {
    let mut node = Box::new(FwNode::new());
    node.seed_opening_preset = false;
    node.init_defaults();
    apply_web_welcome_preset(&mut node);
    node.setlist_bank = SetlistBank::defaults();
    node.global.footswitch_mode = 0;
    node.dsp.tempo_bpm = 124;
    node.battery_pct = 96;
    node.midi_cfg.stomps[0].enabled = true;
    node.midi_cfg.stomps[0].targets[0].kind = 1;
    node.midi_cfg.stomps[0].targets[0].slot = 2; // DST
    node.midi_cfg.stomps[1].enabled = true;
    node.midi_cfg.stomps[1].targets[0].kind = 1;
    node.midi_cfg.stomps[1].targets[0].slot = 9; // DLY
    node.midi_cfg.stomps[2].enabled = true;
    node.midi_cfg.stomps[2].targets[0].kind = 1;
    node.midi_cfg.stomps[2].targets[0].slot = 10; // RVB
    node.midi_cfg.stomps[3].enabled = true;
    node.midi_cfg.stomps[3].targets[0].kind = 2; // TAP
    node
}

fn copy_label_7(src: &[u8]) -> [u8; 7] {
    let mut out = [b' '; 7];
    let n = src.len().min(7);
    out[..n].copy_from_slice(&src[..n]);
    out
}

fn copy_model_20(src: &[u8]) -> [u8; 20] {
    let mut out = [b' '; 20];
    let n = src.len().min(20);
    out[..n].copy_from_slice(&src[..n]);
    out
}

fn build_demo_ext_host() -> HostView {
    let mut controls = [Control {
        label: [b' '; 7],
        value: 127,
    }; CONTROL_COUNT];
    controls[0] = Control {
        label: copy_label_7(b"GAIN"),
        value: 68,
    };
    controls[1] = Control {
        label: copy_label_7(b"MASTER"),
        value: 74,
    };
    controls[2] = Control {
        label: copy_label_7(b"BASS"),
        value: 52,
    };
    controls[3] = Control {
        label: copy_label_7(b"MID"),
        value: 64,
    };
    controls[4] = Control {
        label: copy_label_7(b"TREBLE"),
        value: 60,
    };
    HostView {
        online: true,
        model_count: EXT_HOST_MODELS.len() as u16,
        cursor: 0,
        selected: copy_model_20(EXT_HOST_MODELS[0]),
        active: copy_model_20(EXT_HOST_MODELS[0]),
        controls,
        load_pct: 19,
        notice: Notice::None,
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
        41 => g.adc_input_mode = (g.adc_input_mode as i32 + d).rem_euclid(3) as u8,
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

fn build_selected_model_label(node: &FwNode, sel: usize) -> [u8; 24] {
    let sel_eid = node.dsp.slots[sel].effect_id;
    let sel_c = effect_category_from_id(sel_eid, sel);
    let mut model_lbl = [0u8; 24];
    if !opengp150_core::is_effect_empty(sel_eid) {
        let src_str: &str = if let Some(ufx_slot) = opengp150_core::user_fx_slot_from_id(sel_eid) {
            node.user_fx_slot_display_name(ufx_slot)
        } else if sel_c == 3 {
            let nam_idx = (node.dsp.slots[sel].params[opengp150_core::NAM_SLOT_PARAM_IDX]
                .clamp(1.0, opengp150_core::NAM_BANK as f32)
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

fn page_for_fs_mode(mode: u8) -> UiPage {
    match mode {
        1 => UiPage::StompGig,
        4 => UiPage::SetlistDeck,
        _ => UiPage::Home,
    }
}

impl SimState {
    fn new() -> Box<Self> {
        let node = box_fw_node();
        let mut exp_draft = ExpMenuDraft::new();
        exp_draft.begin(&node.global);
        let save_name = copy_preset_name_for_edit(&node.active_preset[0x2c..0x3c]);
        let nav = LcdNavState::new_for_boot(node.global.startup_view, node.global.footswitch_mode);
        let boot_page = nav.main_view;
        let mut st = Box::new(Self {
            node,
            fb: WasmFb::new_boxed(),
            cache: Box::new(UiRenderCache::new()),
            exp_draft,
            now_ms: 0,
            page: boot_page,
            nav,
            save_prev_page: boot_page,
            selected_block: 4, // AMP slot on Welcome preset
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
            bt_active: true,
            preset_dirty: false,
            meter_level: 34,
            meter_clip: false,
            gr_db_x10: 0,
            cpu_pct: 56,
            dsp_warn: 0,
            mode_toast_until_ms: 0,
            mode_toast_code: 0,
            tap_tempo_until_ms: 0,
            stomp_help_open: false,
            help_page: 0,
            factory_reset_arm: false,
            auto_trim_until_ms: 0,
            auto_trim_peak: 0.0,
            auto_trim_live_peak: 0.0,
            last_auto_trim_bucket: 0,
            strum_env: 0.0,
            strum_phase: 0.0,
            strum_age_s: 0.0,
            strum_note_idx: 4, // E
            strum_octave: 2,
            strum_freq_hz: 82.41,
            strum_cents_drift: 0.0,
            usb_loop_saved_slot: None,
            ext_host: build_demo_ext_host(),
            ext_host_cursor: 0,
            dirty_full: true,
        });
        st.update_cpu_estimate();
        st
    }

    fn is_on_usb_loop_page(&self) -> bool {
        if self.page != UiPage::BlockParams {
            return false;
        }
        let sel = (self.selected_block as usize).min(BLOCK_COUNT - 1);
        let eid = self.node.dsp.slots[sel].effect_id;
        !opengp150_core::is_effect_empty(eid)
            && effect_category_from_id(eid, sel) == CAT_USB_FX_LOOP
    }

    fn restore_usb_loop_slot_if_needed(&mut self) {
        if let Some((slot, prev_eid, prev_on, prev_usb_mode)) = self.usb_loop_saved_slot.take() {
            self.node.dsp.slots[slot].effect_id = prev_eid;
            self.node.dsp.slots[slot].enabled = prev_on;
            self.node.global.usb_mode = prev_usb_mode;
            self.dirty_full = true;
        }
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

    fn update_cpu_estimate(&mut self) {
        let active = self.node.dsp.active_mask().count_ones() as u32;
        let mut pct = 18 + active * 6;
        // Dual amp mix or NAM adds realistic extra load matching RT1062 telemetry
        for i in 0..BLOCK_COUNT {
            if self.node.dsp.slots[i].enabled {
                let eid = self.node.dsp.slots[i].effect_id;
                if is_amp_mix_effect(eid, i) {
                    pct += 11;
                } else if effect_category_from_id(eid, i) == 3 {
                    pct += 14;
                }
            }
        }
        if self.strum_env > 0.02 {
            pct += 2;
        }
        self.cpu_pct = pct.min(95) as u8;
        self.dsp_warn = if self.cpu_pct >= 88 {
            2
        } else if self.cpu_pct >= 70 {
            1
        } else {
            0
        };
    }

    fn trigger_strum(&mut self) {
        // Cycle gently across standard guitar notes on repeated strums (E2, A2, D3, G3)
        const NOTES: [(u8, i8, f32, f32); 4] = [
            (4, 2, 82.41, -2.0),  // E2
            (9, 2, 110.00, 1.5),  // A2
            (2, 3, 146.83, -1.0), // D3
            (7, 3, 196.00, 0.0),  // G3
        ];
        let idx = ((self.now_ms / 137) as usize) % NOTES.len();
        let (note_idx, octave, freq, drift) = if self.node.tuner.enabled {
            NOTES[idx]
        } else {
            NOTES[0]
        };
        self.strum_note_idx = note_idx;
        self.strum_octave = octave;
        self.strum_freq_hz = freq;
        self.strum_cents_drift = drift;
        self.strum_env = 1.0;
        self.strum_age_s = 0.0;
        if self.page == UiPage::AutoTrimWizard && self.auto_trim_until_ms == 0 {
            self.auto_trim_until_ms = self.now_ms.wrapping_add(5000);
            self.auto_trim_peak = 0.0;
        }
        // Immediately run a real DSP block burst so synchronous callers see instant response
        self.run_dsp_blocks(6, 16);
        self.dirty_full = true;
    }

    fn run_dsp_blocks(&mut self, blocks: usize, dt_ms: u32) {
        let sr = self.node.dsp.sample_rate.max(44_100) as f32;
        let mut l = [0.0f32; 64];
        let mut r = [0.0f32; 64];
        let mut in_peak = 0.0f32;
        let mut out_peak = 0.0f32;
        let decay_per_sample = 0.999935f32;

        for _ in 0..blocks {
            if self.strum_env > 0.002 {
                let inc = self.strum_freq_hz * TAU / sr;
                for i in 0..64 {
                    let bright = (1.0 - self.strum_age_s * 1.4).clamp(0.18, 1.0);
                    let p = self.strum_phase;
                    // Realistic plucked power-chord spectrum (root + 5th + octave + pick attack harmonics)
                    let raw = (p.sin() * 0.44
                        + (p * 1.4983).sin() * 0.24
                        + (p * 2.0).sin() * (0.16 * bright)
                        + (p * 3.0).sin() * (0.09 * bright)
                        + (p * 4.0).sin() * (0.05 * bright))
                        * self.strum_env
                        * 0.92;
                    self.strum_phase = (self.strum_phase + inc) % TAU;
                    self.strum_env *= decay_per_sample;
                    self.strum_age_s += 1.0 / sr;
                    l[i] = raw;
                    r[i] = raw;
                    let a = raw.abs();
                    if a > in_peak {
                        in_peak = a;
                    }
                }
            } else {
                self.strum_env = 0.0;
                l.fill(0.0);
                r.fill(0.0);
            }

            self.node.dsp.process_stereo_block(&mut l, &mut r);

            for i in 0..64 {
                let a = l[i].abs().max(r[i].abs());
                if a > out_peak {
                    out_peak = a;
                }
            }
        }

        // Smooth meter fallback when signal decays
        let target_meter = peak_to_meter_pct(out_peak.max(in_peak * 0.65));
        if target_meter >= self.meter_level {
            self.meter_level = target_meter;
        } else {
            self.meter_level = self.meter_level.saturating_sub(((dt_ms / 12).max(1)) as u8);
        }
        self.meter_clip = out_peak >= 0.985;

        // Chromatic Tuner live pitch readout driven by plucked string
        if self.node.tuner.enabled {
            if self.strum_env > 0.04 {
                let settle = (1.0 - self.strum_age_s * 1.1).clamp(0.0, 1.0);
                let cents = (self.strum_cents_drift * 3.0 * settle
                    + (self.strum_age_s * 6.0).sin() * 1.2 * settle)
                    .clamp(-50.0, 50.0) as i8;
                self.node.tuner.note_idx = self.strum_note_idx;
                self.node.tuner.octave = self.strum_octave;
                self.node.tuner.cents = cents;
                self.node.tuner.freq_hz = self.strum_freq_hz;
            } else {
                self.node.tuner.note_idx = 255;
                self.node.tuner.cents = 0;
                self.node.tuner.freq_hz = 0.0;
            }
        }

        // 5s Gain Calibration live peak + peak-hold + countdown
        if self.page == UiPage::AutoTrimWizard {
            self.auto_trim_live_peak = in_peak.max(self.auto_trim_live_peak * 0.86);
            if self.auto_trim_until_ms != 0 {
                if in_peak > self.auto_trim_peak {
                    self.auto_trim_peak = in_peak;
                }
                let rem = if self.auto_trim_until_ms.wrapping_sub(self.now_ms) < 0x8000_0000 {
                    self.auto_trim_until_ms.wrapping_sub(self.now_ms).min(5000) as u16
                } else {
                    self.auto_trim_until_ms = 0;
                    0
                };
                let bucket = rem / 100;
                if bucket != self.last_auto_trim_bucket {
                    self.last_auto_trim_bucket = bucket;
                    self.dirty_full = true;
                }
            }
        }

        self.update_cpu_estimate();
    }

    fn tick(&mut self, dt_ms: u32) {
        let step_ms = dt_ms.clamp(1, 100);
        self.now_ms = self.now_ms.wrapping_add(step_ms);

        // Run real DspEngine blocks proportional to dt_ms (capped for snappy browser FPS)
        let blocks = if self.strum_env > 0.002 {
            ((step_ms as usize * 3) / 16).clamp(1, 6)
        } else {
            1
        };
        self.run_dsp_blocks(blocks, step_ms);

        // Advance Looper playhead smoothly
        if matches!(
            self.node.looper.state,
            LooperState::Playing | LooperState::Recording | LooperState::Overdubbing
        ) {
            let sr = self.node.dsp.sample_rate.max(44_100) as usize;
            let step = (sr * step_ms as usize) / 1000;
            if self.node.looper.state == LooperState::Recording {
                self.node.looper.loop_len =
                    (self.node.looper.loop_len + step).min(LOOPER_MAX_SAMPLES);
                self.node.looper.pos = self.node.looper.loop_len;
            } else if self.node.looper.loop_len > 0 {
                self.node.looper.pos = (self.node.looper.pos + step) % self.node.looper.loop_len;
            }
        }

        // Expire transient banners
        if self.mode_toast_until_ms != 0
            && self.now_ms.wrapping_sub(self.mode_toast_until_ms) < 0x8000_0000
        {
            self.mode_toast_until_ms = 0;
        }
        if self.tap_tempo_until_ms != 0
            && self.now_ms.wrapping_sub(self.tap_tempo_until_ms) < 0x8000_0000
        {
            self.tap_tempo_until_ms = 0;
        }
        if self.save_banner_until_ms != 0
            && self.now_ms.wrapping_sub(self.save_banner_until_ms) < 0x8000_0000
        {
            self.save_banner_until_ms = 0;
        }

        // Gentle simulated USB FX Loop host DSP load movement
        if self.is_on_usb_loop_page() {
            let jitter = ((self.now_ms / 400) % 3) as u8;
            self.ext_host.load_pct = 18 + jitter + u8::from(self.strum_env > 0.05) * 4;
        }
    }

    fn turn_para(&mut self, delta: i8) {
        if delta == 0 {
            return;
        }
        if self.node.tuner.enabled {
            return;
        }
        if self.is_on_usb_loop_page() {
            self.ext_host_cursor = self.ext_host.panel_row(self.ext_host_cursor, delta);
            return;
        }
        match self.page {
            UiPage::StompGig => {
                self.node.step_preset(delta);
                self.clamp_param_menu(false);
                self.preset_dirty = false;
                self.dirty_full = true;
            }
            UiPage::Home | UiPage::CustomMain => {
                self.selected_block =
                    step_selected_in_order(&self.node.dsp.order, self.selected_block, delta);
                self.clamp_param_menu(false);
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
                    let ir_val =
                        self.node.dsp.slots[sel].params[opengp150_core::CAB_IR_SLOT_PARAM_IDX];
                    let nam_pwr =
                        self.node.dsp.slots[sel].params[opengp150_core::NAM_PWR_AMP_PARAM_IDX];
                    let step_dir = if delta >= 0 { 1i16 } else { -1i16 };
                    let mut next_cur =
                        ((self.param_cursor as i16 + step_dir).rem_euclid(count as i16)) as usize;
                    for _ in 0..count {
                        let d = &descs[next_cur];
                        if !opengp150_core::is_cab_param_disabled_for_ir(cat, d.param_idx, ir_val)
                            && !opengp150_core::is_nam_power_param_disabled(
                                cat,
                                d.param_idx,
                                nam_pwr,
                            )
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
                        } else {
                            let _ = adjust_global_item(&mut self.node, cur, delta);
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
                    let _ = adjust_global_eq_item(
                        &mut self.node,
                        self.global_eq_cursor as usize,
                        delta,
                    );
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
                        self.node.global.home_quick_knobs[row] =
                            opengp150_core::lcd_ui::step_valid_quick_knob_target(
                                self.node.global.home_quick_knobs[row],
                                delta,
                                &eids,
                            );
                    } else if row < 6 {
                        let i = row - 3;
                        self.node.global.fssd_quick_knobs[i] =
                            opengp150_core::lcd_ui::step_valid_quick_knob_target(
                                self.node.global.fssd_quick_knobs[i],
                                delta,
                                &eids,
                            );
                    } else if row < 9 {
                        let i = row - 6;
                        self.node.custom_lcd.knob_targets[i] =
                            opengp150_core::lcd_ui::step_valid_quick_knob_target(
                                self.node.custom_lcd.knob_targets[i],
                                delta,
                                &eids,
                            );
                    }
                } else {
                    self.global_eq_cursor = ((self.global_eq_cursor as i16 + delta as i16)
                        .rem_euclid(opengp150_core::lcd_ui::QUICK_KNOB_MENU_ITEMS as i16))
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
                            let bpm =
                                (self.node.drum.bpm as i32 + delta as i32).clamp(40, 250) as u16;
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
                        .rem_euclid(DRUM_MENU_ITEMS as i16))
                        as u8;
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
                self.help_page =
                    ((self.help_page as i16 + d).rem_euclid(HELP_GUIDE_PAGES as i16)) as u8;
                self.dirty_full = true;
            }
            UiPage::Looper | UiPage::AutoTrimWizard => {}
        }
    }

    fn press_para(&mut self) {
        if self.node.tuner.enabled {
            self.node.tuner.mode = if self.node.tuner.mode == 2 { 0 } else { 2 };
            return;
        }
        if self.is_on_usb_loop_page() {
            if self.ext_host_cursor == 0 {
                // Load selected external host NAM model
                self.ext_host.active = self.ext_host.selected;
                self.ext_host.notice = Notice::None;
            }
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
                }
                10 => {
                    self.node.global.fssd_quick_knobs = opengp150_core::DEFAULT_FSSD_QUICK_KNOBS;
                }
                11 => {
                    self.node.custom_lcd.knob_targets = opengp150_core::DEFAULT_FSSD_QUICK_KNOBS;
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
                    27 => {
                        self.page = UiPage::AutoTrimWizard;
                        self.auto_trim_until_ms = self.now_ms.wrapping_add(5000);
                        self.auto_trim_peak = 0.0;
                        self.auto_trim_live_peak = 0.0;
                        self.param_editing = false;
                        self.dirty_full = true;
                    }
                    28 => {
                        if !self.factory_reset_arm {
                            self.factory_reset_arm = true;
                        } else {
                            self.factory_reset_arm = false;
                            self.node.perform_factory_reset(2);
                            apply_web_welcome_preset(&mut self.node);
                            self.node.setlist_bank = SetlistBank::defaults();
                            self.nav = LcdNavState::new_for_boot(
                                self.node.global.startup_view,
                                self.node.global.footswitch_mode,
                            );
                            self.page = self.nav.main_view;
                            self.global_subpage = None;
                            self.selected_block = 4;
                            self.param_editing = false;
                            self.preset_dirty = false;
                            self.dirty_full = true;
                        }
                    }
                    cur if matches!(
                        cur,
                        2 | 3 | 7 | 11 | 14 | 15 | 16 | 18 | 19 | 20 | 21 | 22 | 23 | 29 | 31
                    ) =>
                    {
                        if cur == 7 {
                            self.bt_active = !self.bt_active;
                        } else {
                            let _ = adjust_global_item(&mut self.node, cur, 1);
                            if cur == 18 && self.node.global.footswitch_mode == 1 {
                                self.nav.set_main_view(UiPage::StompGig);
                            }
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
                    let _ = self
                        .exp_draft
                        .commit_into(&mut self.node, self.exp_pct, self.exp2_pct);
                } else {
                    self.param_editing = true;
                }
            }
            UiPage::SetlistDeck => {
                self.page = UiPage::Home;
                self.dirty_full = true;
            }
            UiPage::AutoTrimWizard => {
                let rec = opengp150_core::recommend_gain_calibration_db(
                    self.auto_trim_peak,
                    self.node.global.input_level_db,
                );
                if self.auto_trim_peak >= 0.001 {
                    self.node.global.input_level_db = rec;
                }
                self.auto_trim_until_ms = 0;
                self.page = UiPage::Home;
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
                self.page = self.nav.enter_home_from(UiPage::CustomMain);
                self.dirty_full = true;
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

    fn press_back(&mut self) {
        if self.node.tuner.enabled {
            self.node.tuner.enabled = false;
            self.page = self.nav.pop_tuner_return();
            self.dirty_full = true;
            return;
        }
        if self.is_on_usb_loop_page() {
            self.restore_usb_loop_slot_if_needed();
            self.page = self.nav.pop_return_screen();
            self.param_editing = false;
            self.dirty_full = true;
            return;
        }
        if self.page == UiPage::StompGig && self.stomp_help_open {
            self.stomp_help_open = false;
            self.dirty_full = true;
        } else if matches!(self.page, UiPage::StompGig | UiPage::CustomMain) {
            // Explicit no-op guard: BACK while already on FSSD / Custom stays on FSSD / Custom.
        } else if self.page == UiPage::GlobalMenu && self.factory_reset_arm {
            self.factory_reset_arm = false;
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
            self.page = UiPage::GlobalMenu;
            self.global_subpage = Some(1); // CALIB
            self.global_cursor = 1;
            self.dirty_full = true;
        } else if self.page == UiPage::SavePrompt {
            self.page = self.save_prev_page;
            self.dirty_full = true;
        } else if matches!(
            self.page,
            UiPage::GlobalEqMenu | UiPage::QuickKnobMenu | UiPage::ExpMenu | UiPage::HelpGuide
        ) {
            self.page = UiPage::GlobalMenu;
            self.param_editing = false;
            self.dirty_full = true;
        } else if self.page == UiPage::Home {
            if let Some(target) = self.nav.back_from_home(self.node.global.footswitch_mode) {
                self.page = target;
                self.dirty_full = true;
            }
        } else {
            self.page = self.nav.pop_return_screen();
            self.param_editing = false;
            self.dirty_full = true;
        }
    }

    fn press_global(&mut self) {
        self.restore_usb_loop_slot_if_needed();
        self.node.tuner.enabled = false;
        if self.page == UiPage::GlobalMenu && self.global_subpage.is_none() {
            self.page = self.nav.pop_return_screen();
        } else {
            self.nav.record_enter_overlay(self.page);
            self.page = UiPage::GlobalMenu;
            self.global_subpage = None;
            self.global_cursor = 0;
            self.param_editing = false;
            self.factory_reset_arm = false;
        }
        self.dirty_full = true;
    }

    fn turn_knob(&mut self, knob_idx: usize, delta: i8) {
        if delta == 0 || knob_idx > 2 {
            return;
        }
        if self.is_on_usb_loop_page() {
            if knob_idx == 0 {
                if self.ext_host_cursor == 0 {
                    let count = EXT_HOST_MODELS.len() as i32;
                    let next = (self.ext_host.cursor as i32 + delta as i32).rem_euclid(count) as u16;
                    self.ext_host.cursor = next;
                    self.ext_host.selected = copy_model_20(EXT_HOST_MODELS[next as usize]);
                } else {
                    let ci = (self.ext_host_cursor - 1) as usize;
                    if let Some(ctrl) = self.ext_host.controls.get_mut(ci) {
                        if ctrl.value <= 100 {
                            ctrl.value = (ctrl.value as i32 + delta as i32 * 4).clamp(0, 100) as u8;
                        }
                    }
                }
            } else {
                let sel = (self.selected_block as usize).min(BLOCK_COUNT - 1);
                let p_idx = if knob_idx == 1 {
                    opengp150_core::USB_FX_SEND_PARAM_IDX
                } else {
                    opengp150_core::USB_FX_RETURN_PARAM_IDX
                };
                let step = if self.node.global.fine_param_step { 0.1f32 } else { 0.5f32 };
                let cur = self.node.dsp.slots[sel].params[p_idx];
                let base = if cur.is_finite() { cur } else { 0.0 };
                self.node.dsp.slots[sel].params[p_idx] = (base + delta as f32 * step).clamp(
                    opengp150_core::USB_FX_LEVEL_MIN_DB,
                    opengp150_core::USB_FX_LEVEL_MAX_DB,
                );
            }
            return;
        }
        match self.page {
            UiPage::Home | UiPage::BlockParams => {
                let sel = (self.selected_block as usize).min(BLOCK_COUNT - 1);
                let eid = self.node.dsp.slots[sel].effect_id;
                let is_rotary_edit = self.page == UiPage::BlockParams
                    && opengp150_core::is_rotary_block_edit(
                        self.node.global.startup_view,
                        eid,
                        sel,
                    );
                let row = if self.page == UiPage::Home {
                    knob_idx
                } else if is_rotary_edit {
                    ((self.param_cursor as usize) / 3) * 3 + knob_idx
                } else {
                    (self.param_scroll as usize) + knob_idx
                };
                if is_rotary_edit && row < effect_param_descs(eid, sel).len() {
                    self.param_cursor = row as u8;
                }
                adjust_block_param(&mut self.node, sel, row, delta);
                self.preset_dirty = true;
            }
            UiPage::GlobalMenu => match self.global_subpage {
                None => {
                    self.global_cursor = ((self.global_cursor as i16 + delta as i16)
                        .rem_euclid(GLOBAL_CATEGORY_COUNT as i16))
                        as u8;
                }
                Some(cat) => {
                    let cur = global_subpage_item_idx(cat, self.global_cursor);
                    if cur == 7 {
                        self.bt_active = !self.bt_active;
                    } else {
                        let _ = adjust_global_item(&mut self.node, cur, delta);
                    }
                }
            },
            UiPage::DrumMenu => match knob_idx {
                0 => {
                    self.node.drum.style = ((self.node.drum.style as i16 + delta as i16)
                        .rem_euclid(opengp150_core::drums::DRUM_STYLE_COUNT as i16))
                        as u8;
                }
                1 => {
                    let bpm = (self.node.drum.bpm as i32 + delta as i32 * 2).clamp(40, 250) as u16;
                    self.node.set_drum_bpm(bpm);
                }
                _ => {
                    self.node.drum.volume =
                        (self.node.drum.volume as i32 + delta as i32 * 2).clamp(0, 100) as u8;
                }
            },
            _ => self.turn_para(delta),
        }
    }

    fn press_fs(&mut self, idx: i32, long_press: bool) {
        // idx: 0 = FS A, 1 = FS B, 2 = FS A+B combo
        if idx == 2 {
            self.restore_usb_loop_slot_if_needed();
            if long_press {
                self.node.tuner.enabled = false;
                if self.page == UiPage::Looper {
                    self.page = self.nav.pop_return_screen();
                } else {
                    self.nav.record_enter_overlay(self.page);
                    self.page = UiPage::Looper;
                }
            } else {
                self.node.tuner.enabled = !self.node.tuner.enabled;
                if self.node.tuner.enabled {
                    self.nav.record_enter_tuner(self.page);
                    self.page = UiPage::Home;
                    self.node.tuner.mode = 2; // MUTED
                    self.node.tuner.note_idx = 4;
                    self.node.tuner.octave = 2;
                    self.node.tuner.cents = 0;
                    self.node.tuner.freq_hz = 82.41;
                } else {
                    self.page = self.nav.pop_tuner_return();
                }
            }
            self.dirty_full = true;
            return;
        }

        if self.node.tuner.enabled {
            if idx == 0 {
                self.node.tuner.mode = if self.node.tuner.mode == 2 { 0 } else { 2 };
            } else {
                self.node.tuner.enabled = false;
                self.page = self.nav.pop_tuner_return();
                self.dirty_full = true;
            }
            return;
        }

        if self.page == UiPage::Looper {
            if idx == 0 {
                self.node.looper_action(0); // Rec / Play / Overdub
            } else if long_press {
                self.node.looper_action(3); // Clear
            } else {
                self.node.looper_action(1); // Stop
            }
            self.dirty_full = true;
            return;
        }

        if self.page == UiPage::DrumMenu {
            if idx == 0 {
                self.node.drum.enabled = !self.node.drum.enabled;
            } else {
                self.node.apply_drum_tap_tempo(self.now_ms);
            }
            return;
        }

        if long_press {
            if idx == 0 {
                // Hold FS A: Tap Tempo
                self.node.apply_tap_tempo(9, self.now_ms);
                self.tap_tempo_until_ms = self.now_ms.wrapping_add(2500);
            } else {
                // Hold FS B: Cycle Footswitch Mode (PRESET -> STOMP -> SCENE -> SETLIST)
                let next_mode = match self.node.global.footswitch_mode {
                    0 => 1,
                    1 => 2,
                    2 => 4,
                    _ => 0,
                };
                self.restore_usb_loop_slot_if_needed();
                self.node.global.footswitch_mode = next_mode;
                self.page = page_for_fs_mode(next_mode);
                self.nav.sync_main_page(self.page);
                self.mode_toast_code = next_mode;
                self.mode_toast_until_ms = self.now_ms.wrapping_add(MODE_TOAST_MS);
                self.stomp_help_open = false;
                self.dirty_full = true;
            }
            return;
        }

        // Short tap on FS A (0) or FS B (1)
        match self.page {
            UiPage::CustomMain => {
                self.page = UiPage::Home;
                self.dirty_full = true;
            }
            UiPage::StompGig => {
                let stomp_idx = if idx == 0 { 0 } else { 1 };
                let _ = self
                    .node
                    .trigger_stomp_slot(stomp_idx, true, None, self.now_ms);
            }
            UiPage::SetlistDeck => {
                let d = if idx == 0 { -1 } else { 1 };
                let _ = self.node.step_setlist_song(d);
                self.clamp_param_menu(false);
                self.dirty_full = true;
            }
            _ => {
                if self.node.global.footswitch_mode == 2 {
                    let cur = self.node.active_scenes.active_scene;
                    let next = if idx == 0 {
                        (cur + 3) % 4
                    } else {
                        (cur + 1) % 4
                    };
                    let _ = self.node.select_scene_rt(next);
                } else {
                    self.restore_usb_loop_slot_if_needed();
                    let d = if idx == 0 { -1 } else { 1 };
                    self.node.step_preset(d);
                    self.clamp_param_menu(false);
                    self.preset_dirty = false;
                    self.dirty_full = true;
                }
            }
        }
    }

    fn jump_screen(&mut self, screen_id: i32) {
        if screen_id != 10 {
            self.restore_usb_loop_slot_if_needed();
        }
        self.node.tuner.enabled = false;
        self.param_editing = false;
        self.stomp_help_open = false;
        self.factory_reset_arm = false;
        self.auto_trim_until_ms = 0;

        match screen_id {
            0 => {
                // Home
                self.node.global.footswitch_mode = 0;
                self.page = UiPage::Home;
                self.nav.sync_main_page(UiPage::Home);
                self.selected_block = 4;
                self.meter_level = self.meter_level.max(38);
            }
            1 => {
                // Stomp Deck
                self.node.global.footswitch_mode = 1;
                self.page = UiPage::StompGig;
                self.nav.sync_main_page(UiPage::StompGig);
            }
            2 => {
                // Block Params (CAB slot showcasing Dual Mics + IR Res)
                self.nav.record_enter_overlay(self.page);
                self.page = UiPage::BlockParams;
                self.selected_block = 6;
                self.node.set_slot_power(6, true);
                self.param_cursor = 0;
                self.param_scroll = 0;
                self.clamp_param_menu(false);
            }
            3 => {
                // Chain Editor
                self.nav.record_enter_overlay(self.page);
                self.page = UiPage::EditChain;
                self.selected_block = 4;
            }
            4 => {
                // Global 2x3 Grid
                self.nav.record_enter_overlay(self.page);
                self.page = UiPage::GlobalMenu;
                self.global_subpage = None;
                self.global_cursor = 0;
            }
            5 => {
                // Setlist
                self.node.global.footswitch_mode = 4;
                self.page = UiPage::SetlistDeck;
            }
            6 => {
                // Drums
                self.nav.record_enter_overlay(self.page);
                self.node.drum.enabled = true;
                self.node.drum.style = 14; // Odd 5/4
                self.node.drum.bpm = 132;
                self.node.drum.volume = 75;
                self.page = UiPage::DrumMenu;
                self.drum_cursor = 0;
            }
            7 => {
                // Looper
                self.nav.record_enter_overlay(self.page);
                self.page = UiPage::Looper;
                if self.node.looper.loop_len == 0 {
                    let sr = self.node.dsp.sample_rate as usize;
                    self.node.looper.state = LooperState::Playing;
                    self.node.looper.loop_len = sr * 24;
                    self.node.looper.pos = sr * 9;
                }
            }
            8 => {
                // Tuner
                self.nav.record_enter_tuner(self.page);
                self.page = UiPage::Home;
                self.node.tuner.enabled = true;
                self.node.tuner.mode = 2; // MUTED
                self.node.tuner.note_idx = 4; // E
                self.node.tuner.octave = 2;
                self.node.tuner.cents = 0;
                self.node.tuner.freq_hz = 82.41;
            }
            9 => {
                // Gain Calibration (5s "Strum Hard")
                self.nav.record_enter_overlay(self.page);
                self.page = UiPage::AutoTrimWizard;
                self.auto_trim_until_ms = self.now_ms.wrapping_add(5000);
                self.auto_trim_peak = 0.58;
                self.auto_trim_live_peak = 0.42;
                self.last_auto_trim_bucket = 50;
            }
            10 => {
                // USB FX Loop Co-Host screen
                self.nav.record_enter_overlay(self.page);
                let slot = 3usize;
                if self.usb_loop_saved_slot.is_none() {
                    self.usb_loop_saved_slot = Some((
                        slot,
                        self.node.dsp.slots[slot].effect_id,
                        self.node.dsp.slots[slot].enabled,
                        self.node.global.usb_mode,
                    ));
                }
                self.node.dsp.slots[slot].effect_id = effect_id_for_model(CAT_USB_FX_LOOP, 0);
                self.node.dsp.slots[slot].enabled = true;
                self.node.global.usb_mode = USB_MODE_FX_LOOP;
                self.selected_block = slot as u8;
                self.page = UiPage::BlockParams;
                self.ext_host_cursor = 0;
            }
            _ => {
                self.page = UiPage::Home;
                self.nav.sync_main_page(UiPage::Home);
            }
        }
        self.dirty_full = true;
    }

    fn current_screen_id(&self) -> i32 {
        if self.node.tuner.enabled {
            return 8;
        }
        if self.is_on_usb_loop_page() {
            return 10;
        }
        match self.page {
            UiPage::Home => 0,
            UiPage::StompGig => 1,
            UiPage::BlockParams => 2,
            UiPage::EditChain => 3,
            UiPage::GlobalMenu | UiPage::GlobalEqMenu | UiPage::QuickKnobMenu | UiPage::ExpMenu | UiPage::HelpGuide => 4,
            UiPage::SetlistDeck => 5,
            UiPage::DrumMenu => 6,
            UiPage::Looper => 7,
            UiPage::AutoTrimWizard => 9,
            UiPage::CustomMain => 10,
            UiPage::SavePrompt => 0,
        }
    }

    fn render(&mut self) {
        let sel = (self.selected_block as usize).min(BLOCK_COUNT - 1);
        let mut cats = [0u8; BLOCK_COUNT];
        let mut amp_mix_mask = 0u16;
        let mut amp_mix_active = false;
        for i in 0..BLOCK_COUNT {
            let eid = self.node.dsp.slots[i].effect_id;
            cats[i] = effect_category_from_id(eid, i) as u8;
            if is_amp_mix_effect(eid, i) {
                amp_mix_mask |= 1 << i;
                if self.node.dsp.slots[i].enabled {
                    amp_mix_active = true;
                }
            }
        }
        let sel_eid = self.node.dsp.slots[sel].effect_id;
        let model_lbl = build_selected_model_label(&self.node, sel);
        let ui_global = if self.page == UiPage::ExpMenu && self.exp_cal_step == 0 {
            self.exp_draft.draft
        } else {
            self.node.global
        };

        let li =
            (ui_global.active_setlist_idx as usize).min(opengp150_core::SETLIST_COUNT - 1);
        let sl = &self.node.setlist_bank.lists[li];
        let si =
            (ui_global.active_song_idx as usize).min(opengp150_core::SETLIST_MAX_SONGS - 1);
        let cnt = sl.song_count as usize;
        let next_name: &[u8] = if cnt > 1 {
            let ni = (si + 1) % cnt;
            &sl.songs[ni].name
        } else {
            b""
        };

        let mode_toast = if self.mode_toast_until_ms != 0 {
            Some(FootswitchCtrl::mode_toast_label(self.mode_toast_code))
        } else {
            None
        };
        let tap_active = self.tap_tempo_until_ms != 0;
        let tap_blink = tap_active && ((self.now_ms / 250) & 1) == 0;
        let auto_trim_rem_ms = if self.auto_trim_until_ms != 0
            && self.auto_trim_until_ms.wrapping_sub(self.now_ms) < 0x8000_0000
        {
            self.auto_trim_until_ms.wrapping_sub(self.now_ms).min(5000) as u16
        } else {
            0
        };
        let usb_loop_status = if self.is_on_usb_loop_page() { 2 } else { 0 };

        let ui = LcdUiState {
            slot: self.node.active_slot,
            preset_name: &self.node.active_preset[0x2c..0x3c],
            active_mask: self.node.dsp.active_mask(),
            empty_mask: self.node.dsp.empty_mask(),
            amp_mix_mask,
            amp_mix_active,
            order: &self.node.dsp.order,
            block_categories: &cats,
            block_routes: &self.node.dsp.routes,
            sample_rate: self.node.dsp.sample_rate,
            usb_configured: true,
            cpu_pct: self.cpu_pct,
            dsp_warn: self.dsp_warn,
            tuner_enabled: self.node.tuner.enabled,
            tuner_mode: self.node.tuner.mode,
            tuner_midi_note: self.node.tuner.note_idx,
            tuner_octave: self.node.tuner.octave,
            tuner_cents: self.node.tuner.cents,
            tuner_a4_hz: self.node.tuner.a4_hz,
            tuner_input_src: self.node.tuner.input_src,
            tuner_offset_cents: self.node.tuner.offset_cents,
            tuner_flat_semitones: self.node.tuner.flat_semitones,
            tuner_page: 0,
            drum_enabled: self.node.drum.enabled,
            drum_bpm: self.node.drum.bpm.min(255) as u8,
            drum_style: self.node.drum.style,
            drum_subdivision: self.node.drum.subdivision,
            drum_volume: self.node.drum.volume,
            drum_sync: self.node.drum.sync,
            drum_cursor: self.drum_cursor,
            bootloader_mode: false,
            page: self.page,
            selected_block: sel as u8,
            selected_effect_id: sel_eid,
            selected_model_label: &model_lbl,
            block_params: &self.node.dsp.slots[sel].params,
            param_cursor: self.param_cursor,
            param_scroll: self.param_scroll,
            param_editing: self.param_editing,
            global: &ui_global,
            usb_loop_status,
            usb_loop_diag: (0, 0),
            usb_loop_send_level: (self.meter_level as u16 * 88 / 100) as u8,
            usb_loop_send_clip: self.meter_clip,
            usb_loop_return_level: (self.meter_level as u16 * 74 / 100) as u8,
            usb_loop_return_clip: false,
            ext_host: self.ext_host,
            ext_host_cursor: self.ext_host_cursor,
            global_subpage: self.global_subpage,
            global_cursor: self.global_cursor,
            global_eq_cursor: self.global_eq_cursor,
            exp_cursor: self.exp_cursor,
            exp_pct: self.exp_pct,
            exp_raw: ((self.exp_pct as u32 * 4095) / 100) as u16,
            exp2_pct: self.exp2_pct,
            exp2_raw: ((self.exp2_pct as u32 * 4095) / 100) as u16,
            exp_cal_step: self.exp_cal_step,
            exp_cal_target: self.exp_cal_target,
            exp_draft_dirty: self.exp_draft.dirty,
            save_banner: self.save_banner_until_ms != 0,
            bt_active: self.bt_active,
            save_name: &self.save_name,
            save_cursor: self.save_cursor,
            meter_level: self.meter_level,
            meter_clip: self.meter_clip,
            input_meter_level: (self.meter_level as u16 * 82 / 100) as u8,
            input_meter_peak: ((self.meter_level as u16 * 82 / 100) + 6).min(100) as u8,
            input_meter_clip: self.meter_clip,
            output_meter_peak: (self.meter_level + 5).min(100),
            fssd_knobs: if matches!(self.page, UiPage::StompGig | UiPage::Home) {
                let mut eids = [0u32; BLOCK_COUNT];
                let mut params = [[0.0f32; opengp150_core::MAX_SLOT_PARAMS]; BLOCK_COUNT];
                for i in 0..BLOCK_COUNT {
                    eids[i] = self.node.dsp.slots[i].effect_id;
                    params[i] = self.node.dsp.slots[i].params;
                }
                let targets = if self.page == UiPage::StompGig {
                    self.node.global.fssd_quick_knobs
                } else {
                    self.node.global.home_quick_knobs
                };
                opengp150_core::lcd_ui::build_custom_quick_knobs(
                    targets,
                    self.node.global.output_vol,
                    self.node.dsp.tempo_bpm,
                    self.node.global.input_level_db,
                    &eids,
                    &params,
                    (self.selected_block as usize).min(BLOCK_COUNT - 1),
                    0xFF,
                )
            } else {
                [opengp150_core::lcd_ui::QuickKnobView::EMPTY; 3]
            },
            active_knob_flash: 0xFF,
            custom_lcd: &self.node.custom_lcd,
            custom_eids: None,
            custom_params: None,
            preset_dirty: self.preset_dirty,
            gr_db_x10: self.gr_db_x10,
            battery_pct: self.node.battery_pct,
            battery_charging: false,
            stomp_active_mask: self.node.stomp_active_mask(),
            midi_learn_active: false,
            clock_bpm: self.node.dsp.tempo_bpm,
            midi_cfg: &self.node.midi_cfg,
            ota_pct: None,
            active_scene: self.node.active_scenes.active_scene,
            looper: self
                .node
                .looper
                .status(self.node.dsp.sample_rate, LOOPER_MAX_SAMPLES),
            cpu_guard_banner: false,
            stomp_help_open: self.stomp_help_open,
            help_page: self.help_page,
            mode_toast,
            tap_tempo_active: tap_active,
            tap_blink_on: tap_blink,
            exp1_b_active: self.node.exp1_b_active,
            setlist_name: &sl.name,
            setlist_song_idx: ui_global.active_song_idx,
            setlist_song_count: sl.song_count,
            setlist_now_name: &sl.songs[si].name,
            setlist_next_name: next_name,
            setlist_preset_idx: sl.songs[si].preset_idx as u16,
            setlist_scene_idx: sl.songs[si].default_scene,
            auto_trim_rem_ms,
            auto_trim_peak: self.auto_trim_peak,
            auto_trim_live_peak: self.auto_trim_live_peak,
            auto_trim_rec_db: opengp150_core::recommend_gain_calibration_db(
                self.auto_trim_peak,
                self.node.global.input_level_db,
            ),
            factory_reset_arm: self.factory_reset_arm,
        };

        render_ui_frame(&mut *self.fb, &mut self.cache, &ui, self.dirty_full);
        self.dirty_full = false;
        self.fb.convert_to_rgba();
    }
}

#[allow(static_mut_refs)]
fn sim() -> &'static mut SimState {
    unsafe {
        if SIM.is_none() {
            SIM = Some(SimState::new());
        }
        SIM.as_mut().unwrap()
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn fw_init() {
    #[allow(static_mut_refs)]
    unsafe {
        SIM = Some(SimState::new());
    }
    sim().render();
}

#[unsafe(no_mangle)]
pub extern "C" fn fw_frame_ptr() -> *const u8 {
    sim().fb.rgba8888.as_ptr()
}

#[unsafe(no_mangle)]
pub extern "C" fn fw_frame_len() -> usize {
    RGBA_LEN
}

#[unsafe(no_mangle)]
pub extern "C" fn fw_render() {
    sim().render();
}

#[unsafe(no_mangle)]
pub extern "C" fn fw_turn_para(delta: i32) {
    let d = delta.clamp(-16, 16) as i8;
    sim().turn_para(d);
    sim().render();
}

#[unsafe(no_mangle)]
pub extern "C" fn fw_press_para() {
    sim().press_para();
    sim().render();
}

#[unsafe(no_mangle)]
pub extern "C" fn fw_press_back() {
    sim().press_back();
    sim().render();
}

#[unsafe(no_mangle)]
pub extern "C" fn fw_press_global() {
    sim().press_global();
    sim().render();
}

#[unsafe(no_mangle)]
pub extern "C" fn fw_press_fs(idx: i32, long_press: i32) {
    sim().press_fs(idx, long_press != 0);
    sim().render();
}

#[unsafe(no_mangle)]
pub extern "C" fn fw_turn_knob(knob_idx: i32, delta: i32) {
    if knob_idx >= 0 {
        sim().turn_knob(knob_idx as usize, delta.clamp(-16, 16) as i8);
        sim().render();
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn fw_jump_screen(screen_id: i32) {
    sim().jump_screen(screen_id);
    sim().render();
}

#[unsafe(no_mangle)]
pub extern "C" fn fw_strum() {
    sim().trigger_strum();
    sim().render();
}

#[unsafe(no_mangle)]
pub extern "C" fn fw_tick(dt_ms: u32) {
    sim().tick(dt_ms);
    sim().render();
}

#[unsafe(no_mangle)]
pub extern "C" fn fw_get_screen_id() -> i32 {
    sim().current_screen_id()
}

#[unsafe(no_mangle)]
pub extern "C" fn fw_get_cpu_pct() -> u32 {
    sim().cpu_pct as u32
}

#[unsafe(no_mangle)]
pub extern "C" fn fw_get_meter_pct() -> u32 {
    sim().meter_level as u32
}
