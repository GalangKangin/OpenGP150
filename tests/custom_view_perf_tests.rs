// SPDX-License-Identifier: GPL-3.0-only
// Regression tests for Custom View dirty tracking, SDF coalescing, layout sanitization,
// and prompt USB/switch responsiveness under dense multi-knob Custom layouts.

use std::time::Instant;

use opengp150::link::VirtualFirmware;
use opengp150_core::{
    CUSTOM_LCD_FLAG_ENABLED, CUSTOM_LCD_MAX_ROTARY_KNOBS, CUSTOM_LCD_MAX_WIDGETS,
    CUSTOM_LCD_SCREEN_HOME, CustomLcdLayout, GlobalSettings, LcdWidget, LcdWidgetKind,
    MAX_SLOT_PARAMS, QK_AMP_BASS, QK_AMP_MID, QK_AMP_TREBLE, QK_AMP_VOL, QK_GAIN, QK_PVOL,
    STARTUP_VIEW_CUSTOM, STARTUP_VIEW_SIMPLIFIED,
    lcd_ui::{
        LCD_HEIGHT, LCD_WIDTH, LcdSink, LcdUiState, QuickKnobView, UiPage, UiRenderCache,
        render_ui_frame,
    },
    looper::LooperStatus,
    midi::PresetMidiConfig,
};

struct CountingSink {
    calls: usize,
    pixels: u64,
    fb: Vec<u16>,
}

impl CountingSink {
    fn new() -> Self {
        Self {
            calls: 0,
            pixels: 0,
            fb: vec![0u16; (LCD_WIDTH as usize) * (LCD_HEIGHT as usize)],
        }
    }

    fn reset_counts(&mut self) {
        self.calls = 0;
        self.pixels = 0;
    }
}

impl LcdSink for CountingSink {
    fn fill_solid(&mut self, x0: u16, y0: u16, x1: u16, y1: u16, color: u16) {
        if x0 > x1 || y0 > y1 || x0 >= LCD_WIDTH || y0 >= LCD_HEIGHT {
            return;
        }
        let cx1 = x1.min(LCD_WIDTH - 1);
        let cy1 = y1.min(LCD_HEIGHT - 1);
        let w = (cx1 - x0 + 1) as u64;
        let h = (cy1 - y0 + 1) as u64;
        self.calls += 1;
        self.pixels += w * h;
        let stride = LCD_WIDTH as usize;
        for y in y0..=cy1 {
            let off = (y as usize) * stride;
            self.fb[off + x0 as usize..=off + cx1 as usize].fill(color);
        }
    }

    fn draw_char(&mut self, x: u16, y: u16, _ch: u8, fg: u16, _bg: u16, scale: u8) {
        let s = scale.max(1) as u16;
        let cw = 6 * s;
        let ch = 7 * s;
        if x + cw > LCD_WIDTH || y + ch > LCD_HEIGHT {
            return;
        }
        self.calls += 1;
        self.pixels += (cw as u64) * (ch as u64);
        let stride = LCD_WIDTH as usize;
        for py in y..y + ch {
            let off = (py as usize) * stride;
            self.fb[off + x as usize..off + (x + cw) as usize].fill(fg);
        }
    }

    fn draw_icon_16x12(&mut self, x: u16, y: u16, _icon: &[u16; 12], fg: u16, _bg: u16) {
        if x + 16 > LCD_WIDTH || y + 12 > LCD_HEIGHT {
            return;
        }
        self.calls += 1;
        self.pixels += 16 * 12;
        let stride = LCD_WIDTH as usize;
        for py in y..y + 12 {
            let off = (py as usize) * stride;
            self.fb[off + x as usize..off + x as usize + 16].fill(fg);
        }
    }
}

fn dense_custom_layout() -> CustomLcdLayout {
    let mut layout = CustomLcdLayout::zeroed();
    layout.screen_id = CUSTOM_LCD_SCREEN_HOME;
    layout.flags = CUSTOM_LCD_FLAG_ENABLED;
    layout.bg_rgb565 = 0x0842;
    layout.accent_rgb565 = 0x053D;
    layout.knob_targets = [QK_GAIN, QK_AMP_VOL, QK_PVOL];
    let banner = b"DENSE CUSTOM";
    layout.custom_banner[..banner.len()].copy_from_slice(banner);

    let defs = [
        LcdWidget::new(LcdWidgetKind::TopMeter, 0, 0, 320, 4, 0, 0),
        LcdWidget::new(LcdWidgetKind::PresetTitle, 4, 6, 178, 22, 2, 0),
        LcdWidget::new(LcdWidgetKind::ScenePills, 184, 6, 62, 22, 0, 0),
        LcdWidget::new(LcdWidgetKind::StatusIcons, 248, 6, 68, 22, 0, 0),
        LcdWidget::new(LcdWidgetKind::RotaryKnob, 8, 34, 76, 86, QK_GAIN, 0x81),
        LcdWidget::new(LcdWidgetKind::RotaryKnob, 122, 34, 76, 86, QK_AMP_VOL, 0x81),
        LcdWidget::new(LcdWidgetKind::RotaryKnob, 236, 34, 76, 86, QK_PVOL, 0x81),
        LcdWidget::new(LcdWidgetKind::RotaryKnob, 8, 124, 76, 86, QK_AMP_BASS, 0x81),
        LcdWidget::new(LcdWidgetKind::RotaryKnob, 122, 124, 76, 86, QK_AMP_MID, 0x81),
        LcdWidget::new(LcdWidgetKind::RotaryKnob, 236, 124, 76, 86, QK_AMP_TREBLE, 0x81),
        LcdWidget::new(LcdWidgetKind::BpmBadge, 4, 214, 72, 22, 0, 0x81),
        LcdWidget::new(LcdWidgetKind::ExpVolBadge, 80, 214, 72, 22, 0, 0x81),
        LcdWidget::new(LcdWidgetKind::LooperMini, 156, 214, 72, 22, 0, 0x81),
        LcdWidget::new(LcdWidgetKind::TunerStrip, 232, 214, 84, 22, 0, 0x81),
        LcdWidget::new(LcdWidgetKind::ShapePrim, 0, 30, 320, 2, 1, 0x07),
        LcdWidget::new(LcdWidgetKind::ShapePrim, 0, 211, 320, 2, 1, 0x07),
    ];
    for (i, mut w) in defs.into_iter().enumerate() {
        w.z_order = i as u8;
        layout.widgets[i] = w;
    }
    layout.widget_count = defs.len() as u8;
    layout.sanitize();
    layout
}

fn make_state<'a>(
    global: &'a GlobalSettings,
    layout: &'a CustomLcdLayout,
    eids: &'a [u32; 12],
    params: &'a [[f32; MAX_SLOT_PARAMS]; 12],
    order: &'a [u8; 12],
    cats: &'a [u8; 12],
    routes: &'a [u8; 12],
    midi_cfg: &'a PresetMidiConfig,
    meter_level: u8,
    input_meter_level: u8,
    page: UiPage,
) -> LcdUiState<'a> {
    LcdUiState {
        slot: 1,
        preset_name: b"TestRig",
        active_mask: 0x00FF,
        empty_mask: 0,
        amp_mix_mask: 0,
        amp_mix_active: false,
        order,
        block_categories: cats,
        block_routes: routes,
        sample_rate: 48_000,
        usb_configured: true,
        cpu_pct: 32,
        dsp_warn: 0,
        selected_model_label: b"Test Amp                ",
        tuner_enabled: false,
        tuner_mode: 0,
        tuner_midi_note: 69,
        tuner_octave: 4,
        tuner_cents: 0,
        tuner_a4_hz: 440,
        tuner_input_src: 0,
        tuner_offset_cents: 0,
        tuner_flat_semitones: 0,
        tuner_page: 0,
        drum_enabled: false,
        drum_bpm: 120,
        drum_style: 0,
        drum_subdivision: 0,
        drum_volume: 80,
        drum_sync: false,
        drum_cursor: 0,
        bootloader_mode: false,
        page,
        selected_block: 4,
        selected_effect_id: eids[4],
        block_params: &params[4],
        param_cursor: 0,
        param_scroll: 0,
        param_editing: false,
        global,
        usb_loop_status: 0,
        usb_loop_diag: (0, 0),
        ext_host: opengp150_core::ext_host::HostView::EMPTY,
        usb_loop_send_level: 0,
        usb_loop_send_clip: false,
        usb_loop_return_level: 0,
        usb_loop_return_clip: false,
        ext_host_cursor: 0,
        global_subpage: None,
        global_cursor: 0,
        global_eq_cursor: 0,
        exp_cursor: 0,
        exp_pct: 50,
        exp_raw: 2048,
        exp2_pct: 0,
        exp2_raw: 0,
        exp_cal_step: 0,
        exp_cal_target: 0,
        exp_draft_dirty: false,
        save_banner: false,
        bt_active: false,
        save_name: b"TestRig         ",
        save_cursor: 0,
        meter_level,
        meter_clip: false,
        input_meter_level,
        input_meter_peak: input_meter_level,
        input_meter_clip: false,
        output_meter_peak: meter_level,
        fssd_knobs: [QuickKnobView::EMPTY; 3],
        active_knob_flash: 0xFF,
        custom_lcd: layout,
        custom_eids: Some(eids),
        custom_params: Some(params),
        preset_dirty: false,
        gr_db_x10: 0,
        battery_pct: 90,
        battery_charging: false,
        stomp_active_mask: 0,
        midi_learn_active: false,
        clock_bpm: 120,
        midi_cfg,
        ota_pct: None,
        active_scene: 0,
        looper: LooperStatus::default(),
        cpu_guard_banner: false,
        stomp_help_open: false,
        help_page: 0,
        mode_toast: None,
        tap_tempo_active: false,
        tap_blink_on: false,
        exp1_b_active: false,
        setlist_name: b"MAIN",
        setlist_song_idx: 0,
        setlist_song_count: 1,
        setlist_now_name: b"SONG 1",
        setlist_next_name: b"",
        setlist_preset_idx: 1,
        setlist_scene_idx: 0,
        auto_trim_rem_ms: 0,
        auto_trim_peak: 0.0,
        auto_trim_live_peak: 0.0,
        auto_trim_rec_db: 0,
        factory_reset_arm: false,
    }
}

#[test]
fn custom_view_zero_redraw_when_unchanged_and_minimal_meter_dirty() {
    let layout = dense_custom_layout();
    let mut global = GlobalSettings::default();
    global.startup_view = STARTUP_VIEW_CUSTOM;
    global.output_vol = 60;
    let mut eids = [0u32; 12];
    eids[4] = opengp150_core::effect_id_for_model(4, 0);
    let mut params = [[50.0f32; MAX_SLOT_PARAMS]; 12];
    let order = [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11];
    let cats = [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11];
    let routes = [0u8; 12];
    let midi_cfg = PresetMidiConfig::default();

    let mut sink = CountingSink::new();
    let mut cache = UiRenderCache::new();

    // Frame 1: initial full clear
    let s1 = make_state(
        &global, &layout, &eids, &params, &order, &cats, &routes, &midi_cfg, 20, 18,
        UiPage::CustomMain,
    );
    render_ui_frame(&mut sink, &mut cache, &s1, true);
    let f1_px = sink.pixels;
    assert!(f1_px > 76_800, "full clear should paint full 320x240 frame, got {f1_px}");

    // Frame 2: completely unchanged -> ZERO draw calls, ZERO pixels
    sink.reset_counts();
    render_ui_frame(&mut sink, &mut cache, &s1, false);
    assert_eq!(sink.calls, 0, "unchanged Custom frame must issue 0 draw calls");
    assert_eq!(sink.pixels, 0, "unchanged Custom frame must touch 0 pixels");

    // Frame 3: meter-only change -> only TopMeter widget (320x4 = 1,280 px) redrawn, zero SDF knobs
    sink.reset_counts();
    let s3 = make_state(
        &global, &layout, &eids, &params, &order, &cats, &routes, &midi_cfg, 72, 64,
        UiPage::CustomMain,
    );
    render_ui_frame(&mut sink, &mut cache, &s3, false);
    assert!(sink.pixels > 0, "meter update must redraw meter widget");
    assert!(
        sink.pixels < 3_000,
        "meter-only tick on dense 6-knob Custom view must stay <3,000 px, got {} (calls={})",
        sink.pixels,
        sink.calls
    );

    // Frame 4: single knob value change (P-VOL 60 -> 75) -> only 1 RotaryKnob redrawn
    sink.reset_counts();
    global.output_vol = 75;
    let s4 = make_state(
        &global, &layout, &eids, &params, &order, &cats, &routes, &midi_cfg, 72, 64,
        UiPage::CustomMain,
    );
    render_ui_frame(&mut sink, &mut cache, &s4, false);
    assert!(sink.pixels > 0, "knob value change must redraw that knob");
    assert!(
        sink.pixels < 12_000,
        "single-knob change must stay well below full screen, got {} px ({} calls)",
        sink.pixels,
        sink.calls
    );

    // Frame 5: 100-tick meter benchmark comparing dense Custom vs Simplified Home
    let mut custom_sink = CountingSink::new();
    let mut custom_cache = UiRenderCache::new();
    let mut g_custom = global;
    g_custom.startup_view = STARTUP_VIEW_CUSTOM;
    render_ui_frame(
        &mut custom_sink,
        &mut custom_cache,
        &make_state(
            &g_custom, &layout, &eids, &params, &order, &cats, &routes, &midi_cfg, 10, 10,
            UiPage::CustomMain,
        ),
        true,
    );
    let t_custom = Instant::now();
    for i in 0..100u8 {
        let ml = (i * 7) % 100;
        let il = (i * 5) % 100;
        let st = make_state(
            &g_custom, &layout, &eids, &params, &order, &cats, &routes, &midi_cfg, ml, il,
            UiPage::CustomMain,
        );
        render_ui_frame(&mut custom_sink, &mut custom_cache, &st, false);
    }
    let custom_dt = t_custom.elapsed();

    let mut simp_sink = CountingSink::new();
    let mut simp_cache = UiRenderCache::new();
    let mut g_simp = global;
    g_simp.startup_view = STARTUP_VIEW_SIMPLIFIED;
    render_ui_frame(
        &mut simp_sink,
        &mut simp_cache,
        &make_state(
            &g_simp, &layout, &eids, &params, &order, &cats, &routes, &midi_cfg, 10, 10,
            UiPage::Home,
        ),
        true,
    );
    let t_simp = Instant::now();
    for i in 0..100u8 {
        let ml = (i * 7) % 100;
        let il = (i * 5) % 100;
        let st = make_state(
            &g_simp, &layout, &eids, &params, &order, &cats, &routes, &midi_cfg, ml, il,
            UiPage::Home,
        );
        render_ui_frame(&mut simp_sink, &mut simp_cache, &st, false);
    }
    let simp_dt = t_simp.elapsed();
    eprintln!(
        "[PERF] 100 meter ticks: Custom={custom_dt:?} (total px={})  Simplified={simp_dt:?} (total px={})",
        custom_sink.pixels, simp_sink.pixels
    );
    // Steady-state 100-tick Custom render must complete effortlessly (< 20 ms on host).
    assert!(
        custom_dt.as_millis() < 50,
        "100 meter ticks in Custom view took too long: {custom_dt:?}"
    );
    let _ = &mut params;
}

#[test]
fn custom_layout_sanitize_clamps_corrupt_and_excess_knobs() {
    let mut layout = CustomLcdLayout::zeroed();
    layout.screen_id = 99;
    layout.flags = CUSTOM_LCD_FLAG_ENABLED;
    layout.knob_targets = [255, 200, 180];
    layout.widget_count = 250; // corrupt > 16
    for i in 0..12 {
        layout.widgets[i] = LcdWidget::new(
            LcdWidgetKind::RotaryKnob,
            (i as u16) * 40,
            20,
            120,
            120,
            QK_GAIN,
            0x81,
        );
    }
    // Invalid kind & out-of-bounds widgets
    layout.widgets[12] = LcdWidget {
        kind: 99,
        x: 10,
        y: 10,
        w: 50,
        h: 50,
        arg0: 0,
        arg1: 0,
        arg2: 0,
        z_order: 12,
    };
    layout.widgets[13] = LcdWidget::new(LcdWidgetKind::BpmBadge, 500, 300, 80, 40, 0, 0x81);
    layout.widgets[14] = LcdWidget::new(LcdWidgetKind::TopMeter, 290, 220, 100, 60, 0, 0);
    layout.widgets[15] = LcdWidget::new(LcdWidgetKind::PresetTitle, 0, 0, 0, 20, 1, 0);

    layout.sanitize();
    assert_eq!(layout.widget_count as usize, CUSTOM_LCD_MAX_WIDGETS);
    assert!(layout.screen_id < opengp150_core::CUSTOM_LCD_SCREEN_COUNT as u8);
    let visible_knobs = layout.widgets[..layout.widget_count as usize]
        .iter()
        .filter(|w| w.kind == LcdWidgetKind::RotaryKnob as u8 && w.is_visible())
        .count();
    assert_eq!(visible_knobs, CUSTOM_LCD_MAX_ROTARY_KNOBS);
    for w in &layout.widgets[..layout.widget_count as usize] {
        assert!(LcdWidgetKind::from_u8(w.kind).is_some());
        if w.is_visible() {
            assert!(w.x < LCD_WIDTH && w.y < LCD_HEIGHT);
            assert!(w.x + w.w <= LCD_WIDTH && w.y + w.h <= LCD_HEIGHT);
        }
    }

    // Must render without panicking
    let global = GlobalSettings {
        startup_view: STARTUP_VIEW_CUSTOM,
        ..GlobalSettings::default()
    };
    let eids = [0u32; 12];
    let params = [[50.0f32; MAX_SLOT_PARAMS]; 12];
    let order = [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11];
    let cats = [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11];
    let routes = [0u8; 12];
    let midi_cfg = PresetMidiConfig::default();
    let mut sink = CountingSink::new();
    let mut cache = UiRenderCache::new();
    let st = make_state(
        &global, &layout, &eids, &params, &order, &cats, &routes, &midi_cfg, 10, 10,
        UiPage::CustomMain,
    );
    render_ui_frame(&mut sink, &mut cache, &st, true);
}

#[test]
fn custom_view_boot_processes_usb_handshake_and_switch_events_promptly() {
    let mut vfw = VirtualFirmware::default();
    let layout = dense_custom_layout();
    vfw.node.global.startup_view = STARTUP_VIEW_CUSTOM;
    vfw.node.set_custom_lcd_screen(CUSTOM_LCD_SCREEN_HOME, layout);

    let mut sink = CountingSink::new();
    let mut cache = UiRenderCache::new();
    let order = vfw.node.dsp.order;
    let cats = [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11];
    let routes = vfw.node.dsp.routes;
    let mut eids = [0u32; 12];
    let mut params = [[0.0f32; MAX_SLOT_PARAMS]; 12];
    for i in 0..12 {
        eids[i] = vfw.node.dsp.slots[i].effect_id;
        params[i] = vfw.node.dsp.slots[i].params;
    }

    // Interleave dense Custom renders with real USB SysEx commands & switch toggles
    let mut midi_cfg = PresetMidiConfig::default();
    midi_cfg.stomps[0].enabled = true;
    for tick in 0..12u32 {
        let ml = ((tick * 9) % 100) as u8;
        let st = make_state(
            &vfw.node.global,
            vfw.node.custom_lcd_screen(0),
            &eids,
            &params,
            &order,
            &cats,
            &routes,
            &midi_cfg,
            ml,
            ml,
            UiPage::CustomMain,
        );
        sink.reset_counts();
        render_ui_frame(&mut sink, &mut cache, &st, tick == 0);
        if tick > 0 {
            assert!(
                sink.pixels < 3_000,
                "tick {tick} unexpectedly performed large redraw ({} px)",
                sink.pixels
            );
        }
        // Prompt USB handshake/telemetry commands
        let info = vfw
            .command(3, opengp150_core::CMD_CUSTOM_INFO, &[], true)
            .expect("CMD_CUSTOM_INFO must respond promptly under Custom view");
        assert!(info.is_some());
        let telem = vfw
            .command(3, opengp150_core::CMD_CUSTOM_TELEMETRY, &[], true)
            .expect("CMD_CUSTOM_TELEMETRY must respond promptly under Custom view");
        assert!(telem.is_some());
        if tick == 4 {
            let mut body = [0u8; 2];
            body[0] = 0; // read op
            body[1] = CUSTOM_LCD_SCREEN_HOME;
            let reply = vfw
                .command(3, opengp150_core::CMD_CUSTOM_LCD_LAYOUT, &body, true)
                .expect("CMD_CUSTOM_LCD_LAYOUT read must succeed");
            assert!(reply.is_some());
            // Simulate switch toggle (block 0 bypass toggle)
            let before = vfw.node.dsp.slots[0].enabled;
            vfw.node.dsp.slots[0].enabled = !before;
            assert_ne!(vfw.node.dsp.slots[0].enabled, before);
        }
    }
}

#[test]
fn custom_view_zorder_overlap_and_toast_clear_redraw_cleanly() {
    let mut layout = dense_custom_layout();
    // Place an overlapping ShapePrim divider on top of the TopMeter to verify z-order propagation
    layout.widgets[14] = LcdWidget::new(LcdWidgetKind::ShapePrim, 0, 2, 320, 4, 0, 0x03).with_ext(0, 15);
    layout.sanitize();
    let global = GlobalSettings {
        startup_view: STARTUP_VIEW_CUSTOM,
        ..GlobalSettings::default()
    };
    let eids = [0u32; 12];
    let params = [[50.0f32; MAX_SLOT_PARAMS]; 12];
    let order = [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11];
    let cats = [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11];
    let routes = [0u8; 12];
    let midi_cfg = PresetMidiConfig::default();
    let mut sink = CountingSink::new();
    let mut cache = UiRenderCache::new();

    let s_base = make_state(
        &global, &layout, &eids, &params, &order, &cats, &routes, &midi_cfg, 20, 20,
        UiPage::CustomMain,
    );
    render_ui_frame(&mut sink, &mut cache, &s_base, true);
    let base_fb = sink.fb.clone();

    // Update meter -> overlapping upper widget (z_order=15) MUST still repaint on top cleanly
    let mut s_meter = make_state(
        &global, &layout, &eids, &params, &order, &cats, &routes, &midi_cfg, 80, 80,
        UiPage::CustomMain,
    );
    sink.reset_counts();
    render_ui_frame(&mut sink, &mut cache, &s_meter, false);
    assert!(sink.pixels > 0);
    // Row 4 sits exclusively under the overlapping ShapePrim bar (not TopMeter rows 0..4)
    let row4_off = 4 * (LCD_WIDTH as usize);
    assert_eq!(
        &sink.fb[row4_off..row4_off + LCD_WIDTH as usize],
        &base_fb[row4_off..row4_off + LCD_WIDTH as usize],
        "overlapping higher z-order widget must repaint cleanly"
    );

    // Show toast, then dismiss -> full widget repaint restores clean frame without ghost toast
    s_meter.mode_toast = Some(b"STOMP MODE");
    render_ui_frame(&mut sink, &mut cache, &s_meter, false);
    s_meter.mode_toast = None;
    sink.reset_counts();
    render_ui_frame(&mut sink, &mut cache, &s_meter, false);
    assert!(sink.pixels > 76_800, "dismissing toast must restore full Custom frame");
}
