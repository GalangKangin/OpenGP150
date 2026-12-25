// SPDX-License-Identifier: GPL-3.0-only
// OpenGP150 — Desktop GP-150 Hardware Emulator (`--emulator` & `--headless-screenshot <path>`).
// Runs the exact `opengp150_core::lcd_ui` 320x240 RGB565 firmware renderer and `FootswitchCtrl`
// gesture state machine backed by a real `FwNode` DSP/MIDI/Preset engine.

use std::fs::{self, File};
use std::io::Write;
use std::path::PathBuf;
use std::time::Instant;

use eframe::egui;
use opengp150_core::crc32_ieee;
use opengp150_core::fs_ctrl::{
    FS_BIT_A, FS_BIT_B, FootswitchCtrl, FsAction, FsContext, MODE_TOAST_MS,
};
use opengp150_core::fw_node::FwNode;
use opengp150_core::lcd_ui::{
    LCD_HEIGHT, LCD_WIDTH, LcdSink, LcdUiState, UiPage, UiRenderCache, render_ui_frame,
};
use opengp150_core::midi::{MidiMessage, MidiTransport};
use opengp150_core::{BLOCK_COUNT, effect_category_from_id, is_amp_mix_effect};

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
        raw.push(0); // filter type: None
        let start = y * width * 4;
        raw.extend_from_slice(&rgba[start..start + width * 4]);
    }
    // zlib stream with uncompressed deflate blocks (max 65535 bytes each)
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
    ihdr[8] = 8; // bit depth
    ihdr[9] = 6; // RGBA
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

fn render_node_to_fb(
    node: &FwNode,
    fb: &mut FramebufferSink,
    cache: &mut UiRenderCache,
    page: UiPage,
    selected_block: u8,
    param_cursor: u8,
    param_scroll: u8,
    param_editing: bool,
    global_cursor: u8,
    exp_pct: u8,
    mode_toast: Option<&[u8]>,
    tap_tempo_active: bool,
    tap_blink_on: bool,
    stomp_help_open: bool,
    help_page: u8,
    full_clear: bool,
) {
    let sel = (selected_block as usize).min(BLOCK_COUNT - 1);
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
    let sel_c = effect_category_from_id(sel_eid, sel);
    let mut model_lbl = [0u8; 24];
    let fallback = opengp150_core::model_name(
        sel_c,
        opengp150_core::effect_model_from_id(sel_eid, sel),
    )
    .1;
    let n = fallback.len().min(24);
    model_lbl[..n].copy_from_slice(&fallback.as_bytes()[..n]);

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
        cpu_pct: 42,
        dsp_warn: 0,
        tuner_enabled: node.tuner.enabled,
        tuner_mode: node.tuner.mode,
        tuner_midi_note: node.tuner.note_idx,
        tuner_octave: node.tuner.octave,
        tuner_cents: node.tuner.cents,
        drum_enabled: node.drum.enabled,
        drum_bpm: node.drum.bpm.min(255) as u8,
        drum_style: node.drum.style,
        drum_subdivision: node.drum.subdivision,
        drum_volume: node.drum.volume,
        drum_sync: node.drum.sync,
        drum_cursor: 0,
        bootloader_mode: false,
        page,
        selected_block: sel as u8,
        selected_effect_id: sel_eid,
        selected_model_label: &model_lbl,
        block_params: &node.dsp.slots[sel].params,
        param_cursor,
        param_scroll,
        param_editing,
        global: &node.global,
        global_cursor,
        global_eq_cursor: 0,
        exp_cursor: 0,
        exp_pct,
        exp_raw: ((exp_pct as u32 * 4095) / 100) as u16,
        exp2_pct: 0,
        exp2_raw: 0,
        exp_cal_step: 0,
        exp_cal_target: 0,
        exp_draft_dirty: false,
        save_banner: false,
        bt_active: false,
        save_name: &[b' '; 16],
        save_cursor: 0,
        meter_level: 36,
        meter_clip: false,
        preset_dirty: false,
        gr_db_x10: 0,
        battery_pct: 94,
        battery_charging: false,
        stomp_active_mask: node.stomp_active_mask(),
        midi_learn_active: false,
        clock_bpm: node.dsp.tempo_bpm,
        midi_cfg: &node.midi_cfg,
        ota_pct: None,
        active_scene: node.active_scenes.active_scene,
        looper: node.looper.status(
            node.dsp.sample_rate,
            opengp150_core::looper::LOOPER_MAX_SAMPLES,
        ),
        cpu_guard_banner: false,
        stomp_help_open,
        help_page,
        mode_toast,
        tap_tempo_active,
        tap_blink_on,
        exp1_b_active: node.exp1_b_active,
        setlist_name: b"Live Set 1",
        setlist_song_idx: 0,
        setlist_song_count: 4,
        setlist_now_name: node.active_preset[0x2C..0x3C].as_ref(),
        setlist_next_name: b"Clean Verse",
        setlist_preset_idx: node.active_slot,
        setlist_scene_idx: node.active_scenes.active_scene,
        auto_trim_rem_ms: 2800,
        auto_trim_peak: 0.65,
        auto_trim_rec_db: opengp150_core::recommend_input_trim_db(0.65, node.global.input_level_db),
        factory_reset_arm: false,
    };
    render_ui_frame(fb, cache, &ui, full_clear);
}

fn build_demo_node() -> FwNode {
    let mut node = FwNode::new();
    node.init_defaults();
    node.global.footswitch_mode = 1; // Stomp Deck
    node.dsp.tempo_bpm = 120;
    node.battery_pct = 94;
    node.set_slot_power(9, true); // DLY ON
    node.set_slot_power(10, true); // RVB ON
    node.set_slot_power(4, true); // AMP ON
    node.set_slot_power(6, true); // CAB ON
    node.midi_cfg.stomps[0].enabled = true;
    node.midi_cfg.stomps[0].targets[0].kind = 1;
    node.midi_cfg.stomps[0].targets[0].slot = 9; // DLY
    node.midi_cfg.stomps[1].enabled = true;
    node.midi_cfg.stomps[1].targets[0].kind = 1;
    node.midi_cfg.stomps[1].targets[0].slot = 10; // RVB
    node.midi_cfg.stomps[2].enabled = true;
    node.midi_cfg.stomps[2].targets[0].kind = 2; // AMP A/B
    node.midi_cfg.stomps[3].enabled = true;
    node.midi_cfg.stomps[3].targets[0].kind = 5; // TUNER
    node
}

/// Renders the full-screen Stomp Deck LCD frame headlessly to a crisp `640x480` PNG.
pub fn run_headless_screenshot(path: &str) -> Result<(), String> {
    let node = build_demo_node();
    let mut fb = FramebufferSink::new();
    let mut cache = UiRenderCache::new();
    render_node_to_fb(
        &node,
        &mut fb,
        &mut cache,
        UiPage::StompGig,
        4,
        0,
        0,
        false,
        0,
        50,
        None,
        false,
        false,
        false,
        0,
        true,
    );
    let (w, h, rgba) = fb.to_rgba_scaled(2);
    let p = std::path::Path::new(path);
    write_png_rgba(p, w, h, &rgba)?;
    println!("Saved GP-150 emulator screenshot: {} ({w}x{h})", p.display());
    Ok(())
}

/// Renders a specific emulator LCD screen (`stomp`, `setlist`, `rhythm`, `autotrim`) headlessly to PNG.
pub fn run_headless_page_screenshot(screen: &str, path: &str) -> Result<(), String> {
    let mut node = build_demo_node();
    let mut fb = FramebufferSink::new();
    let mut cache = UiRenderCache::new();
    match screen.trim().to_ascii_lowercase().as_str() {
        "setlist" => {
            node.setlist_bank = opengp150_core::SetlistBank::defaults();
            let sl = &node.setlist_bank.lists[0];
            opengp150_core::lcd_ui::render_setlist_deck(
                &mut fb,
                &sl.songs[0].name,
                sl.songs[0].preset_idx as u16,
                sl.songs[0].default_scene,
                (sl.songs[0].bpm_tenths / 10).max(40),
                88,
                &sl.name,
                0,
                sl.song_count,
                &sl.songs[1].name,
            );
        }
        "rhythm" | "drum" => {
            node.drum.enabled = true;
            node.drum.style = 14; // Odd 5/4 showcase
            node.drum.bpm = 132;
            node.drum.volume = 75;
            render_node_to_fb(
                &node, &mut fb, &mut cache, UiPage::DrumMenu, 4, 0, 0, false,
                0, 50, None, false, false, false, 0, true,
            );
        }
        "autotrim" | "trim" => {
            opengp150_core::lcd_ui::render_auto_trim_wizard(
                &mut fb,
                2800,
                0.71,
                node.global.input_level_db,
                opengp150_core::recommend_input_trim_db(0.71, node.global.input_level_db),
            );
        }
        _ => {
            render_node_to_fb(
                &node, &mut fb, &mut cache, UiPage::StompGig, 4, 0, 0, false,
                0, 50, None, false, false, false, 0, true,
            );
        }
    }
    let (w, h, rgba) = fb.to_rgba_scaled(2);
    let p = std::path::Path::new(path);
    write_png_rgba(p, w, h, &rgba)?;
    println!("Saved GP-150 emulator screenshot ({screen}): {} ({w}x{h})", p.display());
    Ok(())
}

struct EmulatorApp {
    node: FwNode,
    fb: FramebufferSink,
    cache: UiRenderCache,
    tex: Option<egui::TextureHandle>,
    fs_ctrl: FootswitchCtrl,
    start_instant: Instant,
    page: UiPage,
    selected_block: u8,
    param_cursor: u8,
    param_scroll: u8,
    param_editing: bool,
    global_cursor: u8,
    exp_pct: u8,
    scale: usize,
    mode_toast_until_ms: u32,
    mode_toast_code: u8,
    stomp_help_open: bool,
    help_page: u8,
    fs_a_down: bool,
    fs_b_down: bool,
    fs_ab_down: bool,
    recording_dir: Option<PathBuf>,
    rec_frame_idx: u32,
    last_rec_ms: u32,
    status_msg: String,
    dirty_full: bool,
}

impl EmulatorApp {
    fn new() -> Self {
        Self {
            node: build_demo_node(),
            fb: FramebufferSink::new(),
            cache: UiRenderCache::new(),
            tex: None,
            fs_ctrl: FootswitchCtrl::new(),
            start_instant: Instant::now(),
            page: UiPage::StompGig,
            selected_block: 4,
            param_cursor: 0,
            param_scroll: 0,
            param_editing: false,
            global_cursor: 0,
            exp_pct: 50,
            scale: 2,
            mode_toast_until_ms: 0,
            mode_toast_code: 0,
            stomp_help_open: false,
            help_page: 0,
            fs_a_down: false,
            fs_b_down: false,
            fs_ab_down: false,
            recording_dir: None,
            rec_frame_idx: 0,
            last_rec_ms: 0,
            status_msg: "Ready · Hold FS B=Mode · Hold FS A=Tap · Space=A+B Tuner".to_string(),
            dirty_full: true,
        }
    }

    fn now_ms(&self) -> u32 {
        self.start_instant.elapsed().as_millis() as u32
    }

    fn apply_fs_action(&mut self, action: FsAction, now_ms: u32) {
        match action {
            FsAction::None => {}
            FsAction::TunerToggle => {
                self.node.tuner.enabled = !self.node.tuner.enabled;
                if self.node.tuner.enabled {
                    self.page = UiPage::Home;
                    self.node.tuner.note_idx = 4; // E
                    self.node.tuner.octave = 2;
                    self.node.tuner.cents = 0;
                    self.status_msg = "Tuner ON ([A] Mute/Bypass, [B] Exit)".to_string();
                } else {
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
                self.status_msg = "Tuner Exit".to_string();
                self.dirty_full = true;
            }
            FsAction::CycleQuickMode(m) => {
                self.node.global.footswitch_mode = m;
                self.page = if m == 1 { UiPage::StompGig } else { UiPage::Home };
                self.mode_toast_code = m;
                self.mode_toast_until_ms = now_ms.wrapping_add(MODE_TOAST_MS);
                self.dirty_full = true;
                self.status_msg = format!(
                    "Mode switched -> {}",
                    match m {
                        1 => "STOMP",
                        2 => "SCENE",
                        _ => "PRESET",
                    }
                );
            }
            FsAction::CycleAllMode => {
                let m = (self.node.global.footswitch_mode + 1) % 4;
                self.node.global.footswitch_mode = m;
                self.mode_toast_code = m;
                self.mode_toast_until_ms = now_ms.wrapping_add(MODE_TOAST_MS);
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
                self.page = if self.page == UiPage::Looper {
                    UiPage::Home
                } else {
                    UiPage::Looper
                };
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
                self.node.step_preset(d);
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
        let (kb_a, kb_b, kb_ab) = ctx.input(|i| {
            if i.key_pressed(egui::Key::ArrowLeft) {
                self.selected_block = ((self.selected_block as i16 - 1).rem_euclid(12)) as u8;
            }
            if i.key_pressed(egui::Key::ArrowRight) {
                self.selected_block = ((self.selected_block as i16 + 1).rem_euclid(12)) as u8;
            }
            if i.key_pressed(egui::Key::Enter) {
                if matches!(self.page, UiPage::Home | UiPage::StompGig) {
                    self.page = UiPage::BlockParams;
                } else {
                    self.param_editing = !self.param_editing;
                }
                self.dirty_full = true;
            }
            if i.key_pressed(egui::Key::Escape) {
                self.page = if self.node.global.footswitch_mode == 1 {
                    UiPage::StompGig
                } else {
                    UiPage::Home
                };
                self.param_editing = false;
                self.stomp_help_open = false;
                self.dirty_full = true;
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
            UiPage::StompGig => FsContext::StompDeck,
            UiPage::Looper => FsContext::Looper,
            UiPage::DrumMenu => FsContext::Drum,
            _ => FsContext::Normal,
        };
        let act = self.fs_ctrl.update(
            mask,
            now_ms,
            fctx,
            self.node.tuner.enabled,
            self.node.global.footswitch_mode,
            0,
        );
        self.apply_fs_action(act, now_ms);
        if self.mode_toast_until_ms != 0 && !self.fs_ctrl.mode_toast_active(now_ms) {
            self.mode_toast_until_ms = 0;
        }
        let bpm = self.node.dsp.tempo_bpm.clamp(40, 300) as u32;
        let beat_ms = (60_000 / bpm).max(150);
        let blink_on = self.fs_ctrl.tap_tempo_active && (now_ms % beat_ms) < (beat_ms / 3);
        let toast = if self.mode_toast_until_ms != 0 {
            Some(FootswitchCtrl::mode_toast_label(self.mode_toast_code))
        } else {
            None
        };

        render_node_to_fb(
            &self.node,
            &mut self.fb,
            &mut self.cache,
            self.page,
            self.selected_block,
            self.param_cursor,
            self.param_scroll,
            self.param_editing,
            self.global_cursor,
            self.exp_pct,
            toast,
            self.fs_ctrl.tap_tempo_active,
            blink_on,
            self.stomp_help_open,
            self.help_page,
            self.dirty_full,
        );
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
                    ui.heading("OpenGP150 Hardware Emulator");
                    ui.separator();
                    for s in [1usize, 2, 3] {
                        if ui.selectable_label(self.scale == s, format!("{s}x")).clicked() {
                            self.scale = s;
                        }
                    }
                    ui.separator();
                    if ui.button("Save Screenshot (PNG)").clicked() {
                        self.save_screenshot();
                    }
                    let rec_lbl = if self.recording_dir.is_some() {
                        format!("Stop Rec ({}f)", self.rec_frame_idx)
                    } else {
                        "Record Frames".to_string()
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
                ui.add_space(8.0);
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
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    if ui.button("HOME").clicked() {
                        self.page = UiPage::Home;
                        self.dirty_full = true;
                    }
                    if ui.button("STOMP").clicked() {
                        self.page = UiPage::StompGig;
                        self.dirty_full = true;
                    }
                    if ui.button("EDIT").clicked() {
                        self.page = UiPage::BlockParams;
                        self.dirty_full = true;
                    }
                    if ui.button("GLOBAL").clicked() {
                        self.page = UiPage::GlobalMenu;
                        self.dirty_full = true;
                    }
                    if ui.button("LOOPER").clicked() {
                        self.page = UiPage::Looper;
                        self.dirty_full = true;
                    }
                    ui.separator();
                    let resp_l = ui.button("◀ PARA");
                    if resp_l.clicked() {
                        match self.page {
                            UiPage::BlockParams if self.param_editing => {
                                let s = self.selected_block.min(11) as usize;
                                let p = self.param_cursor as usize;
                                let eid = self.node.dsp.slots[s].effect_id;
                                if let Some(d) = opengp150_core::effect_param_descs(eid, s).get(p) {
                                    let next = (self.node.dsp.slots[s].params[p] - d.step).clamp(d.min, d.max);
                                    self.node.set_slot_param(s, p, next);
                                }
                            }
                            UiPage::BlockParams => {
                                self.param_cursor = self.param_cursor.saturating_sub(1);
                            }
                            UiPage::GlobalMenu => {
                                self.global_cursor = self.global_cursor.saturating_sub(1);
                            }
                            _ => {
                                self.selected_block = ((self.selected_block as i16 - 1).rem_euclid(12)) as u8;
                            }
                        }
                        self.dirty_full = true;
                    }
                    if ui.button("PARA ●").clicked() {
                        self.param_editing = !self.param_editing;
                        self.dirty_full = true;
                    }
                    if ui.button("PARA ▶").clicked() {
                        match self.page {
                            UiPage::BlockParams if self.param_editing => {
                                let s = self.selected_block.min(11) as usize;
                                let p = self.param_cursor as usize;
                                let eid = self.node.dsp.slots[s].effect_id;
                                if let Some(d) = opengp150_core::effect_param_descs(eid, s).get(p) {
                                    let next = (self.node.dsp.slots[s].params[p] + d.step).clamp(d.min, d.max);
                                    self.node.set_slot_param(s, p, next);
                                }
                            }
                            UiPage::BlockParams => {
                                self.param_cursor = self.param_cursor.saturating_add(1).min(17);
                            }
                            UiPage::GlobalMenu => {
                                self.global_cursor = self.global_cursor.saturating_add(1).min((opengp150_core::lcd_ui::GLOBAL_MENU_ITEMS - 1) as u8);
                            }
                            _ => {
                                self.selected_block = ((self.selected_block as i16 + 1).rem_euclid(12)) as u8;
                            }
                        }
                        self.dirty_full = true;
                    }
                    if ui.button("SAVE").clicked() {
                        self.node.save_active_to_bank();
                        self.dirty_full = true;
                    }
                });
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    let sc_idx = self.node.active_scenes.active_scene.min(3) as usize;
                    let sc_code = self.node.global.scene_led_colors[sc_idx];
                    let led_rgb = |code: u8| -> egui::Color32 {
                        match code {
                            1 => egui::Color32::from_rgb(229, 57, 53),
                            2 => egui::Color32::from_rgb(67, 209, 88),
                            3 => egui::Color32::from_rgb(242, 169, 59),
                            4 => egui::Color32::from_rgb(41, 182, 246),
                            5 => egui::Color32::from_rgb(236, 64, 122),
                            6 => egui::Color32::from_rgb(38, 198, 218),
                            _ => egui::Color32::from_rgb(42, 48, 58),
                        }
                    };
                    let a_col = if blink_on {
                        egui::Color32::from_rgb(232, 197, 71)
                    } else if sw_a {
                        let c = self.node.midi_cfg.stomps[0].led_color;
                        if c > 0 { led_rgb(c) } else { egui::Color32::from_rgb(67, 209, 88) }
                    } else if sc_code > 0 {
                        led_rgb(sc_code)
                    } else {
                        egui::Color32::from_rgb(42, 48, 58)
                    };
                    let b_col = if sw_b {
                        let c = self.node.midi_cfg.stomps[1].led_color;
                        if c > 0 { led_rgb(c) } else { egui::Color32::from_rgb(41, 182, 246) }
                    } else if sc_code > 0 {
                        led_rgb(sc_code)
                    } else {
                        egui::Color32::from_rgb(42, 48, 58)
                    };
                    let r_a = ui.add(egui::Button::new("  FS A  ").fill(a_col).min_size(egui::vec2(100.0, 42.0)));
                    self.fs_a_down = r_a.is_pointer_button_down_on();
                    let r_b = ui.add(egui::Button::new("  FS B  ").fill(b_col).min_size(egui::vec2(100.0, 42.0)));
                    self.fs_b_down = r_b.is_pointer_button_down_on();
                    let r_ab = ui.add(egui::Button::new("FS A+B (Tuner)").min_size(egui::vec2(120.0, 42.0)));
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
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    ui.label("MIDI Test:");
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

/// Opens the interactive GP-150 Hardware Emulator window.
pub fn run_emulator_gui() -> Result<(), String> {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([720.0, 690.0])
            .with_min_inner_size([420.0, 420.0]),
        ..Default::default()
    };
    eframe::run_native(
        "OpenGP150 Hardware Emulator",
        options,
        Box::new(|_cc| Ok(Box::new(EmulatorApp::new()))),
    )
    .map_err(|e| format!("Emulator window error: {e}"))
}
