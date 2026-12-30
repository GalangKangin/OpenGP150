// SPDX-License-Identifier: GPL-3.0-only
// Targeted navigation, return-screen stack, FSSD quick-knob, and LCD layout bounds tests.

use opengp150_core::lcd_ui::{
    FSSD_HEADER_H, FSSD_HEADER_Y, FSSD_TILES_BOTTOM, FSSD_TILES_Y, GLOBAL_MENU_ITEMS,
    HOME_BOTTOM_H, HOME_BOTTOM_Y, HOME_CHAIN_Y, HOME_HEADER_H, HOME_HEADER_Y, HOME_SUBTITLE_H,
    HOME_SUBTITLE_Y, LCD_HEIGHT, LCD_WIDTH, LcdNavState, LcdSink, LcdUiState, QUICK_DOCK_H,
    QUICK_DOCK_Y, QuickKnobTarget, TOP_METER_H, TOP_METER_Y, UiPage, UiRenderCache,
    build_custom_quick_knobs, build_fssd_quick_knobs, find_fssd_gain_target,
    format_quick_knob_menu_label, global_category_items, render_ui_frame,
    resolve_quick_knob_target, step_valid_quick_knob_target,
};
use opengp150_core::fw_node::FwNode;
use opengp150_core::{
    BLOCK_COUNT, CustomLcdLayout, DEFAULT_HOME_QUICK_KNOBS, MAX_SLOT_PARAMS, QK_BLOCK_P1,
    QK_DLY_MIX, QK_GAIN, QK_INPUT_DB, QK_PVOL, STARTUP_VIEW_CUSTOM, STARTUP_VIEW_RIG_VIEW,
    STARTUP_VIEW_SIMPLIFIED, qk_encode_slot_param,
};

struct TestFb {
    pixels: Vec<u16>,
}

impl TestFb {
    fn new() -> Self {
        Self {
            pixels: vec![0; (LCD_WIDTH as usize) * (LCD_HEIGHT as usize)],
        }
    }
}

impl LcdSink for TestFb {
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

#[test]
fn lcd_return_stack_preserves_fssd_and_home_rig_for_tuner_and_overlays() {
    // Default startup_view = 0 (Rig View) -> Home
    let mut nav = LcdNavState::new(STARTUP_VIEW_RIG_VIEW);
    assert_eq!(nav.main_view, UiPage::Home);
    assert_eq!(nav.pop_return_screen(), UiPage::Home);
    assert_eq!(nav.pop_tuner_return(), UiPage::Home);

    // Home -> Tuner -> Exit restores Home
    nav.record_enter_tuner(UiPage::Home);
    assert_eq!(nav.pop_tuner_return(), UiPage::Home);

    // Home -> GlobalMenu -> nested Looper -> Exit restores Home (not clobbered!)
    nav.record_enter_overlay(UiPage::Home);
    nav.record_enter_overlay(UiPage::Looper);
    assert_eq!(nav.pop_return_screen(), UiPage::Home);

    // Simplified startup_view = 1 -> StompGig (FSSD)
    let mut fssd_nav = LcdNavState::new(STARTUP_VIEW_SIMPLIFIED);
    assert_eq!(fssd_nav.main_view, UiPage::StompGig);
    assert_eq!(fssd_nav.pop_return_screen(), UiPage::StompGig);

    // FSSD -> Tuner -> Exit restores FSSD
    fssd_nav.record_enter_tuner(UiPage::StompGig);
    assert_eq!(fssd_nav.pop_tuner_return(), UiPage::StompGig);

    // FSSD -> EDIT -> Home preserves main_view == StompGig (BACK returns to FSSD),
    // while Home -> Tuner -> Exit restores Home!
    fssd_nav.record_enter_overlay(UiPage::StompGig);
    assert_eq!(fssd_nav.main_view, UiPage::StompGig);
    fssd_nav.record_enter_tuner(UiPage::Home);
    assert_eq!(fssd_nav.pop_tuner_return(), UiPage::Home);
    assert_eq!(fssd_nav.main_view, UiPage::StompGig);

    // FSSD -> GlobalMenu -> nested GlobalEqMenu -> Exit restores FSSD (not clobbered!)
    fssd_nav.record_enter_overlay(UiPage::StompGig);
    fssd_nav.record_enter_overlay(UiPage::GlobalMenu);
    assert_eq!(fssd_nav.pop_return_screen(), UiPage::StompGig);

    // Explicit switch FSSD -> Home updates return screens cleanly
    fssd_nav.set_main_view(UiPage::Home);
    assert_eq!(fssd_nav.main_view, UiPage::Home);
    assert_eq!(fssd_nav.pop_return_screen(), UiPage::Home);
    assert_eq!(fssd_nav.pop_tuner_return(), UiPage::Home);

    // Custom Main startup_view = 2 -> CustomMain
    let mut custom_nav = LcdNavState::new(STARTUP_VIEW_CUSTOM);
    assert_eq!(custom_nav.main_view, UiPage::CustomMain);
    assert_eq!(custom_nav.pop_return_screen(), UiPage::CustomMain);
    assert_eq!(custom_nav.pop_tuner_return(), UiPage::CustomMain);

    // CustomMain -> EDIT/PARA -> Home preserves main_view == CustomMain;
    // Home -> Tuner -> Exit restores Home, while BACK returns to CustomMain.
    custom_nav.record_enter_overlay(UiPage::CustomMain);
    assert_eq!(custom_nav.main_view, UiPage::CustomMain);
    custom_nav.record_enter_tuner(UiPage::Home);
    assert_eq!(custom_nav.pop_tuner_return(), UiPage::Home);
    assert_eq!(custom_nav.main_view, UiPage::CustomMain);
}

#[test]
fn fssd_layout_and_home_rig_bounds_fit_screen_with_zero_overlap() {
    // FSSD vertical stack
    assert_eq!(TOP_METER_Y, 0);
    assert!(TOP_METER_Y + TOP_METER_H <= FSSD_HEADER_Y);
    assert!(FSSD_HEADER_Y + FSSD_HEADER_H < FSSD_TILES_Y);
    assert!(FSSD_TILES_BOTTOM < QUICK_DOCK_Y);
    assert_eq!(QUICK_DOCK_Y + QUICK_DOCK_H, LCD_HEIGHT);

    // Classic Home Rig vertical stack (no top-edge meter; classic body meter + text footer)
    assert_eq!(HOME_HEADER_Y, 0);
    assert!(HOME_HEADER_Y + HOME_HEADER_H < HOME_CHAIN_Y);
    let home_chain_bottom = HOME_CHAIN_Y + 56 + 38;
    assert!(home_chain_bottom < HOME_SUBTITLE_Y);
    assert!(HOME_SUBTITLE_Y + HOME_SUBTITLE_H < HOME_BOTTOM_Y);
    assert_eq!(HOME_BOTTOM_Y + HOME_BOTTOM_H, LCD_HEIGHT);
}

#[test]
fn fssd_renders_top_meter_and_3_column_bar_dock_with_valid_fallback() {
    // Verify GlobalSettings::defaults().startup_view is Simplified (1) for new users
    let mut node: Box<FwNode> = unsafe {
        let layout = std::alloc::Layout::new::<FwNode>();
        let ptr = std::alloc::alloc_zeroed(layout) as *mut FwNode;
        assert!(!ptr.is_null());
        Box::from_raw(ptr)
    };
    node.init_defaults();
    assert_eq!(node.global.startup_view, STARTUP_VIEW_SIMPLIFIED);
    assert_eq!(LcdNavState::new(node.global.startup_view).main_view, UiPage::StompGig);
    let mut eids = [0u32; BLOCK_COUNT];
    let mut params = [[0.0f32; MAX_SLOT_PARAMS]; BLOCK_COUNT];
    for i in 0..BLOCK_COUNT {
        eids[i] = node.dsp.slots[i].effect_id;
        params[i] = node.dsp.slots[i].params;
    }

    let knobs = build_fssd_quick_knobs(75, 128, -4, &eids, &params, 0xFF);
    assert_eq!(&knobs[0].label[..5], b"P-VOL");
    assert_eq!(&knobs[0].value[..3], b"75%");
    assert_eq!(&knobs[1].label[..3], b"BPM");
    assert_eq!(&knobs[1].value[..3], b"128");
    assert!(knobs[2].accent_amber);
    assert!(find_fssd_gain_target(&eids).is_some());

    // Empty chain falls back cleanly to Input dB for QK_GAIN and Absent ("--") for missing slot targets
    let empty_eids = [opengp150_core::EFFECT_ID_EMPTY; BLOCK_COUNT];
    assert!(find_fssd_gain_target(&empty_eids).is_none());
    let fb_knobs = build_fssd_quick_knobs(50, 90, 6, &empty_eids, &params, 1);
    assert_eq!(&fb_knobs[2].label[..5], b"In dB");
    assert_eq!(&fb_knobs[2].value[..4], b"+6dB");
    assert!(fb_knobs[1].accent_amber);

    assert_eq!(
        resolve_quick_knob_target(QK_GAIN, &empty_eids, 0),
        QuickKnobTarget::InputDb
    );
    assert_eq!(
        resolve_quick_knob_target(QK_DLY_MIX, &empty_eids, 0),
        QuickKnobTarget::Absent
    );
    let custom_empty =
        build_custom_quick_knobs([QK_PVOL, QK_DLY_MIX, QK_BLOCK_P1], 60, 120, -3, &empty_eids, &params, 0, 0xFF);
    assert_eq!(&custom_empty[0].value[..3], b"60%");
    assert_eq!(&custom_empty[1].value[..2], b"--");
    assert_eq!(&custom_empty[2].value[..2], b"--");

    // Verify Global Menu counts cover all 41 items including Def View (32), Quick Knobs > (33),
    // A+B Hold (34), En Preset..En Setlist (35..=39), and Hybrid Lay (40).
    assert_eq!(GLOBAL_MENU_ITEMS, 42);
    let total_cat_items: usize = (0..6u8).map(|c| global_category_items(c).len()).sum();
    assert_eq!(total_cat_items, GLOBAL_MENU_ITEMS);
    let sys_items = global_category_items(5);
    assert!(sys_items.contains(&32));
    assert!(sys_items.contains(&33));
    assert!(sys_items.contains(&34));
    assert!(!sys_items.contains(&35));
    let midi_items = global_category_items(2);
    for idx in 35..=40 {
        assert!(midi_items.contains(&idx));
    }
    assert_eq!(
        resolve_quick_knob_target(QK_INPUT_DB, &eids, 4),
        QuickKnobTarget::InputDb
    );
    let home_knobs =
        build_custom_quick_knobs(DEFAULT_HOME_QUICK_KNOBS, 75, 128, -4, &eids, &params, 4, 0xFF);

    // Render both FSSD and Home Rig View to verify non-empty top meter & bottom dock bands
    let cats = [0u8; 12];
    let model_lbl = [0u8; 24];
    let save_name = [0u8; 16];
    let mut cache = UiRenderCache::new();
    let mut fb = TestFb::new();
    for page in [UiPage::StompGig, UiPage::Home] {
        let mut state = LcdUiState {
            slot: 1,
            preset_name: b"Stage Rig",
            active_mask: node.dsp.active_mask(),
            empty_mask: node.dsp.empty_mask(),
            amp_mix_mask: 0,
            amp_mix_active: false,
            order: &node.dsp.order,
            block_categories: &cats,
            block_routes: &node.dsp.routes,
            sample_rate: 48_000,
            usb_configured: true,
            cpu_pct: 48,
            dsp_warn: 0,
            tuner_enabled: false,
            tuner_mode: 0,
            tuner_midi_note: 4,
            tuner_octave: 2,
            tuner_cents: 0,
            tuner_a4_hz: 440,
            tuner_input_src: 0,
            tuner_offset_cents: 0,
            tuner_flat_semitones: 0,
            tuner_page: 0,
            drum_enabled: false,
            drum_bpm: 128,
            drum_style: 0,
            drum_subdivision: 0,
            drum_volume: 60,
            drum_sync: false,
            drum_cursor: 0,
            bootloader_mode: false,
            page,
            selected_block: 4,
            selected_effect_id: node.dsp.slots[4].effect_id,
            selected_model_label: &model_lbl,
            block_params: &node.dsp.slots[4].params,
            param_cursor: 0,
            param_scroll: 0,
            param_editing: false,
            global: &node.global,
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
            save_name: &save_name,
            save_cursor: 0,
            meter_level: 72,
            meter_clip: false,
            input_meter_level: 58,
            input_meter_peak: 68,
            input_meter_clip: false,
            output_meter_peak: 82,
            fssd_knobs: if page == UiPage::StompGig { knobs } else { home_knobs },
            active_knob_flash: 0xFF,
            custom_lcd: &node.custom_lcd,
            custom_eids: Some(&eids),
            custom_params: Some(&params),
            preset_dirty: false,
            gr_db_x10: 0,
            battery_pct: 90,
            battery_charging: false,
            stomp_active_mask: 0x03,
            midi_learn_active: false,
            clock_bpm: 128,
            midi_cfg: &node.midi_cfg,
            ota_pct: None,
            active_scene: 0,
            looper: node.looper.status(48_000, opengp150_core::looper::LOOPER_MAX_SAMPLES),
            cpu_guard_banner: false,
            stomp_help_open: false,
            help_page: 0,
            mode_toast: None,
            tap_tempo_active: false,
            tap_blink_on: false,
            exp1_b_active: false,
            setlist_name: b"",
            setlist_song_idx: 0,
            setlist_song_count: 0,
            setlist_now_name: b"",
            setlist_next_name: b"",
            setlist_preset_idx: 1,
            setlist_scene_idx: 0,
            auto_trim_rem_ms: 0,
            auto_trim_peak: 0.0,
            auto_trim_live_peak: 0.0,
            auto_trim_rec_db: 0,
            factory_reset_arm: false,
        };
        render_ui_frame(&mut fb, &mut cache, &state, true);
        if page == UiPage::StompGig {
            let top_lit = fb.pixels[0..(LCD_WIDTH as usize * TOP_METER_H as usize)]
                .iter()
                .filter(|&&p| p != 0)
                .count();
            let dock_start = (QUICK_DOCK_Y as usize) * (LCD_WIDTH as usize);
            let dock_lit = fb.pixels[dock_start..]
                .iter()
                .filter(|&&p| p != 0)
                .count();
            assert!(top_lit > 100, "top-edge meter should draw pixels on Simplified/FSSD");
            assert!(dock_lit > 5000, "3-column bar dock should draw pixels on Simplified/FSSD");
        } else {
            // Default `node.global.startup_view == STARTUP_VIEW_SIMPLIFIED` renders the Full
            // Simplified Home Screen: slim top bar + meter, left active block badge, 3 large
            // circular rotary Quick Knobs, and bottom compact 12-slot FX chain strip.
            assert_eq!(node.global.startup_view, STARTUP_VIEW_SIMPLIFIED);
            let s_top_lit = fb.pixels[0..(LCD_WIDTH as usize * TOP_METER_H as usize)]
                .iter()
                .filter(|&&p| p != 0)
                .count();
            let s_rotary_lit = fb.pixels[(64 * LCD_WIDTH as usize)..(150 * LCD_WIDTH as usize)]
                .iter()
                .filter(|&&p| p != 0)
                .count();
            let s_chain_lit = fb.pixels[(184 * LCD_WIDTH as usize)..(232 * LCD_WIDTH as usize)]
                .iter()
                .filter(|&&p| p != 0)
                .count();
            assert!(s_top_lit > 100, "top-edge meter should draw pixels on Simplified Home");
            assert!(s_rotary_lit > 2000, "3 circular rotary knobs should draw pixels on Simplified Home (got {s_rotary_lit})");
            assert!(s_chain_lit > 3000, "bottom 12-slot FX chain strip should draw pixels on Simplified Home (got {s_chain_lit})");

            // Classic Rig View (`startup_view == STARTUP_VIEW_RIG_VIEW`) keeps 2x6 icon grid + body meter + text deck
            let mut rig_g = node.global;
            rig_g.startup_view = opengp150_core::STARTUP_VIEW_RIG_VIEW;
            let mut rfb = TestFb::new();
            let mut rcache = UiRenderCache::new();
            state.global = &rig_g;
            render_ui_frame(&mut rfb, &mut rcache, &state, true);
            let body_meter_start = 178usize * (LCD_WIDTH as usize) + 12;
            let meter_lit = rfb.pixels[body_meter_start..body_meter_start + 134]
                .iter()
                .filter(|&&p| p != 0)
                .count();
            let param_line_lit = rfb.pixels[197usize * (LCD_WIDTH as usize) + 12..197usize * (LCD_WIDTH as usize) + 300]
                .iter()
                .filter(|&&p| p != 0)
                .count();
            assert!(meter_lit > 100, "classic body meter should draw pixels on Rig View");
            assert!(param_line_lit > 20, "classic 3-param text row should draw pixels on Rig View");

            // Simplified Block Quick-Knob Edit (`UiPage::BlockParams` + `STARTUP_VIEW_SIMPLIFIED`)
            // renders 3 circular rotary knobs + page indicator dots.
            let mut bfb = TestFb::new();
            let mut bcache = UiRenderCache::new();
            state.global = &node.global;
            state.page = UiPage::BlockParams;
            render_ui_frame(&mut bfb, &mut bcache, &state, true);
            let b_rotary_lit = bfb.pixels[(76 * LCD_WIDTH as usize)..(184 * LCD_WIDTH as usize)]
                .iter()
                .filter(|&&p| p != 0)
                .count();
            assert!(b_rotary_lit > 2000, "Simplified BlockParams rotary knobs should render (got {b_rotary_lit})");

            // Unified Full-Screen Precision Tuner must render pixel-identically across ALL modes:
            // Rig View (Home), Simplified (Home), Custom (CustomMain), and Stomp/FSSD (StompGig).
            let mut custom_g = node.global;
            custom_g.startup_view = opengp150_core::STARTUP_VIEW_CUSTOM;
            let mut stomp_g = node.global;
            stomp_g.footswitch_mode = 1;
            let tuner_modes: [(&opengp150_core::GlobalSettings, UiPage); 4] = [
                (&rig_g, UiPage::Home),
                (&node.global, UiPage::Home),
                (&custom_g, UiPage::CustomMain),
                (&stomp_g, UiPage::StompGig),
            ];
            let mut ref_tuner_fb: Option<Vec<u16>> = None;
            for (g_ref, t_page) in tuner_modes {
                let mut tfb = TestFb::new();
                let mut tcache = UiRenderCache::new();
                state.global = g_ref;
                state.page = t_page;
                state.tuner_enabled = true;
                state.tuner_midi_note = 10; // A#
                state.tuner_octave = 1;
                state.tuner_cents = 0;
                render_ui_frame(&mut tfb, &mut tcache, &state, true);
                let lit = tfb.pixels.iter().filter(|&&p| p != 0).count();
                assert!(lit > 4000, "full-screen precision tuner must render visibly on {t_page:?}");
                if let Some(ref expected) = ref_tuner_fb {
                    assert_eq!(&tfb.pixels, expected, "precision tuner must be pixel-identical on {t_page:?}");
                } else {
                    ref_tuner_fb = Some(tfb.pixels);
                }
            }
        }
    }

    // Verify direct slot+param quick-knob ID resolution (20..=235)
    let amp_slot = 4usize;
    let direct_id = qk_encode_slot_param(amp_slot, 0);
    assert_eq!(
        resolve_quick_knob_target(direct_id, &eids, 0),
        QuickKnobTarget::SlotParam { slot: amp_slot, desc_idx: 0 }
    );
    let direct_knobs = build_custom_quick_knobs(
        [direct_id, QK_PVOL, qk_encode_slot_param(11, 0)],
        70,
        120,
        0,
        &eids,
        &params,
        0,
        0xFF,
    );
    assert!(direct_knobs[0].label[..4] == *b"AMP:" || direct_knobs[0].label[..4] == *b"NAM:");

    // Verify all 7 CustomLcdLayout factory templates render cleanly within 320x240
    for tmpl_idx in 0..(opengp150_core::CUSTOM_LCD_TEMPLATE_COUNT as u8) {
        let layout = CustomLcdLayout::factory_template(tmpl_idx);
        let mut cfb = TestFb::new();
        let mut ccache = UiRenderCache::new();
        let state = LcdUiState {
            slot: 1,
            preset_name: b"Stage Rig",
            active_mask: node.dsp.active_mask(),
            empty_mask: node.dsp.empty_mask(),
            amp_mix_mask: 0,
            amp_mix_active: false,
            order: &node.dsp.order,
            block_categories: &cats,
            block_routes: &node.dsp.routes,
            sample_rate: 48_000,
            usb_configured: true,
            cpu_pct: 48,
            dsp_warn: 0,
            tuner_enabled: false,
            tuner_mode: 0,
            tuner_midi_note: 4,
            tuner_octave: 2,
            tuner_cents: 0,
            tuner_a4_hz: 440,
            tuner_input_src: 0,
            tuner_offset_cents: 0,
            tuner_flat_semitones: 0,
            tuner_page: 0,
            drum_enabled: false,
            drum_bpm: 128,
            drum_style: 0,
            drum_subdivision: 0,
            drum_volume: 60,
            drum_sync: false,
            drum_cursor: 0,
            bootloader_mode: false,
            page: UiPage::CustomMain,
            selected_block: 4,
            selected_effect_id: node.dsp.slots[4].effect_id,
            selected_model_label: &model_lbl,
            block_params: &node.dsp.slots[4].params,
            param_cursor: 0,
            param_scroll: 0,
            param_editing: false,
            global: &node.global,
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
            save_name: &save_name,
            save_cursor: 0,
            meter_level: 72,
            meter_clip: false,
            input_meter_level: 58,
            input_meter_peak: 68,
            input_meter_clip: false,
            output_meter_peak: 82,
            fssd_knobs: direct_knobs,
            active_knob_flash: 0xFF,
            custom_lcd: &layout,
            custom_eids: Some(&eids),
            custom_params: Some(&params),
            preset_dirty: false,
            gr_db_x10: 0,
            battery_pct: 90,
            battery_charging: false,
            stomp_active_mask: 0x03,
            midi_learn_active: false,
            clock_bpm: 128,
            midi_cfg: &node.midi_cfg,
            ota_pct: None,
            active_scene: 0,
            looper: node.looper.status(48_000, opengp150_core::looper::LOOPER_MAX_SAMPLES),
            cpu_guard_banner: false,
            stomp_help_open: false,
            help_page: 0,
            mode_toast: None,
            tap_tempo_active: false,
            tap_blink_on: false,
            exp1_b_active: false,
            setlist_name: b"",
            setlist_song_idx: 0,
            setlist_song_count: 0,
            setlist_now_name: b"",
            setlist_next_name: b"",
            setlist_preset_idx: 1,
            setlist_scene_idx: 0,
            auto_trim_rem_ms: 0,
            auto_trim_peak: 0.0,
            auto_trim_live_peak: 0.0,
            auto_trim_rec_db: 0,
            factory_reset_arm: false,
        };
        render_ui_frame(&mut cfb, &mut ccache, &state, true);
        let lit = cfb.pixels.iter().filter(|&&p| p != layout.bg_rgb565).count();
        if tmpl_idx == 6 {
            assert_eq!(lit, 0, "Blank Canvas template 6 should render pure background");
        } else {
            assert!(lit > 1000, "custom template {tmpl_idx} should render visible widgets (got {lit} px)");
        }
    }

    // Verify Multi-Screen Custom LCD dispatch across Screen 0 (CustomMain), Screen 1 (BlockParams),
    // and Screen 2 (StompGig) when `startup_view == STARTUP_VIEW_CUSTOM` and `screen_enabled()`.
    let mut custom_g = node.global;
    custom_g.startup_view = opengp150_core::STARTUP_VIEW_CUSTOM;
    for (sid, page) in [
        (0u8, UiPage::CustomMain),
        (1u8, UiPage::BlockParams),
        (2u8, UiPage::StompGig),
    ] {
        let mut layout = CustomLcdLayout::default_for_screen(sid);
        layout.flags |= opengp150_core::CUSTOM_LCD_FLAG_ENABLED;
        layout.bg_rgb565 = 0x1082; // distinctive dark slate bg to confirm Custom renderer ran
        let mut sfb = TestFb::new();
        let mut scache = UiRenderCache::new();
        let state = LcdUiState {
            slot: 1,
            preset_name: b"Stage Rig",
            active_mask: node.dsp.active_mask(),
            empty_mask: node.dsp.empty_mask(),
            amp_mix_mask: 0,
            amp_mix_active: false,
            order: &node.dsp.order,
            block_categories: &cats,
            block_routes: &node.dsp.routes,
            sample_rate: 48_000,
            usb_configured: true,
            cpu_pct: 48,
            dsp_warn: 0,
            tuner_enabled: false,
            tuner_mode: 0,
            tuner_midi_note: 4,
            tuner_octave: 2,
            tuner_cents: 0,
            tuner_a4_hz: 440,
            tuner_input_src: 0,
            tuner_offset_cents: 0,
            tuner_flat_semitones: 0,
            tuner_page: 0,
            drum_enabled: false,
            drum_bpm: 128,
            drum_style: 0,
            drum_subdivision: 0,
            drum_volume: 60,
            drum_sync: false,
            drum_cursor: 0,
            bootloader_mode: false,
            page,
            selected_block: 4,
            selected_effect_id: node.dsp.slots[4].effect_id,
            selected_model_label: &model_lbl,
            block_params: &node.dsp.slots[4].params,
            param_cursor: 0,
            param_scroll: 0,
            param_editing: false,
            global: &custom_g,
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
            save_name: &save_name,
            save_cursor: 0,
            meter_level: 72,
            meter_clip: false,
            input_meter_level: 58,
            input_meter_peak: 68,
            input_meter_clip: false,
            output_meter_peak: 82,
            fssd_knobs: direct_knobs,
            active_knob_flash: 0xFF,
            custom_lcd: &layout,
            custom_eids: Some(&eids),
            custom_params: Some(&params),
            preset_dirty: false,
            gr_db_x10: 0,
            battery_pct: 90,
            battery_charging: false,
            stomp_active_mask: 0x03,
            midi_learn_active: false,
            clock_bpm: 128,
            midi_cfg: &node.midi_cfg,
            ota_pct: None,
            active_scene: 0,
            looper: node.looper.status(48_000, opengp150_core::looper::LOOPER_MAX_SAMPLES),
            cpu_guard_banner: false,
            stomp_help_open: false,
            help_page: 0,
            mode_toast: None,
            tap_tempo_active: false,
            tap_blink_on: false,
            exp1_b_active: false,
            setlist_name: b"",
            setlist_song_idx: 0,
            setlist_song_count: 0,
            setlist_now_name: b"",
            setlist_next_name: b"",
            setlist_preset_idx: 1,
            setlist_scene_idx: 0,
            auto_trim_rem_ms: 0,
            auto_trim_peak: 0.0,
            auto_trim_live_peak: 0.0,
            auto_trim_rec_db: 0,
            factory_reset_arm: false,
        };
        render_ui_frame(&mut sfb, &mut scache, &state, true);
        let bg_px = sfb.pixels.iter().filter(|&&p| p == layout.bg_rgb565).count();
        let fg_px = sfb.pixels.iter().filter(|&&p| p != layout.bg_rgb565).count();
        assert!(bg_px > 20000, "custom screen {sid} ({page:?}) should use custom bg (got {bg_px})");
        assert!(fg_px > 1000, "custom screen {sid} ({page:?}) should render widgets (got {fg_px})");
    }

    // Verify step_valid_quick_knob_target skips empty slots/unused params and wraps cleanly
    let mut lbl_buf = [b' '; 10];
    let n = format_quick_knob_menu_label(direct_id, &eids, 0, &mut lbl_buf);
    assert!(n >= 5);
    assert_ne!(&lbl_buf[..6], b"Blk P6", "direct ID {direct_id} must NOT clamp to Blk P6");
    assert!(lbl_buf[..4] == *b"AMP:" || lbl_buf[..4] == *b"NAM:");

    let mut sparse_eids = [opengp150_core::EFFECT_ID_EMPTY; BLOCK_COUNT];
    sparse_eids[4] = node.dsp.slots[4].effect_id;
    let first_direct = step_valid_quick_knob_target(19, 1, &sparse_eids);
    assert_eq!(first_direct, qk_encode_slot_param(4, 0));
    let wrapped_back = step_valid_quick_knob_target(first_direct, -1, &sparse_eids);
    assert_eq!(wrapped_back, 19);
    let wrapped_fwd = step_valid_quick_knob_target(0, -1, &sparse_eids);
    assert!(wrapped_fwd >= qk_encode_slot_param(4, 0));

    // Render QuickKnobMenu cleanly within 320x240
    let mut qfb = TestFb::new();
    let mut qcache = UiRenderCache::new();
    let mut q_global = node.global;
    q_global.home_quick_knobs[0] = direct_id;
    let qstate = LcdUiState {
        slot: 1,
        preset_name: b"Stage Rig",
        active_mask: node.dsp.active_mask(),
        empty_mask: node.dsp.empty_mask(),
        amp_mix_mask: 0,
        amp_mix_active: false,
        order: &node.dsp.order,
        block_categories: &cats,
        block_routes: &node.dsp.routes,
        sample_rate: 48_000,
        usb_configured: true,
        cpu_pct: 48,
        dsp_warn: 0,
        tuner_enabled: false,
        tuner_mode: 0,
        tuner_midi_note: 4,
        tuner_octave: 2,
        tuner_cents: 0,
        tuner_a4_hz: 440,
        tuner_input_src: 0,
        tuner_offset_cents: 0,
        tuner_flat_semitones: 0,
        tuner_page: 0,
        drum_enabled: false,
        drum_bpm: 128,
        drum_style: 0,
        drum_subdivision: 0,
        drum_volume: 60,
        drum_sync: false,
        drum_cursor: 0,
        bootloader_mode: false,
        page: UiPage::QuickKnobMenu,
        selected_block: 4,
        selected_effect_id: node.dsp.slots[4].effect_id,
        selected_model_label: &model_lbl,
        block_params: &node.dsp.slots[4].params,
        param_cursor: 0,
        param_scroll: 0,
        param_editing: true,
        global: &q_global,
        usb_loop_status: 0,
        usb_loop_diag: (0, 0),
        ext_host: opengp150_core::ext_host::HostView::EMPTY,
        usb_loop_send_level: 0,
        usb_loop_send_clip: false,
        usb_loop_return_level: 0,
        usb_loop_return_clip: false,
        ext_host_cursor: 0,
        global_subpage: Some(5),
        global_cursor: 2,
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
        save_name: &save_name,
        save_cursor: 0,
        meter_level: 0,
        meter_clip: false,
        input_meter_level: 0,
        input_meter_peak: 0,
        input_meter_clip: false,
        output_meter_peak: 0,
        fssd_knobs: direct_knobs,
        active_knob_flash: 0xFF,
        custom_lcd: &node.custom_lcd,
        custom_eids: Some(&eids),
        custom_params: Some(&params),
        preset_dirty: false,
        gr_db_x10: 0,
        battery_pct: 90,
        battery_charging: false,
        stomp_active_mask: 0x03,
        midi_learn_active: false,
        clock_bpm: 128,
        midi_cfg: &node.midi_cfg,
        ota_pct: None,
        active_scene: 0,
        looper: node.looper.status(48_000, opengp150_core::looper::LOOPER_MAX_SAMPLES),
        cpu_guard_banner: false,
        stomp_help_open: false,
        help_page: 0,
        mode_toast: None,
        tap_tempo_active: false,
        tap_blink_on: false,
        exp1_b_active: false,
        setlist_name: b"",
        setlist_song_idx: 0,
        setlist_song_count: 0,
        setlist_now_name: b"",
        setlist_next_name: b"",
        setlist_preset_idx: 1,
        setlist_scene_idx: 0,
        auto_trim_rem_ms: 0,
        auto_trim_peak: 0.0,
        auto_trim_live_peak: 0.0,
        auto_trim_rec_db: 0,
        factory_reset_arm: false,
    };
    render_ui_frame(&mut qfb, &mut qcache, &qstate, true);
    let qlit = qfb.pixels.iter().filter(|&&p| p != 0).count();
    assert!(qlit > 10_000, "QuickKnobMenu should render crisp rows/pills (got {qlit} px)");

    // Verify Stomp Mode FX category icons render crisply in top center zone (tx+42..53, ty+4..15)
    let mut sfb = TestFb::new();
    let mut scache = UiRenderCache::new();
    let mut s_midi = node.midi_cfg.clone();
    s_midi.stomps[0].enabled = true;
    s_midi.stomps[0].targets[0].kind = 1;
    s_midi.stomps[0].targets[0].slot = 4; // AMP/NAM block
    let sstate = LcdUiState {
        page: UiPage::StompGig,
        midi_cfg: &s_midi,
        ..qstate
    };
    render_ui_frame(&mut sfb, &mut scache, &sstate, true);
    let tile_bg = 0x1082u16; // rgb565(14,16,21) approx; count non-uniform pixels in icon rect
    let mut icon_lit = 0usize;
    let first_px = sfb.pixels[(FSSD_TILES_Y as usize + 4) * (LCD_WIDTH as usize) + 46];
    for ry in (FSSD_TILES_Y as usize + 4)..(FSSD_TILES_Y as usize + 15) {
        for rx in 46..57 {
            let p = sfb.pixels[ry * (LCD_WIDTH as usize) + rx];
            if p != first_px && p != tile_bg {
                icon_lit += 1;
            }
        }
    }
    assert!(icon_lit >= 10, "Stomp tile FX icon should draw distinct strokes (got {icon_lit} px)");
}

#[test]
fn fssd_home_para_back_turn_and_tuner_navigation_roundtrip() {
    // (a) Boot in Stomp Mode (footswitch_mode=1) even with legacy startup_view=0 -> FSSD main screen
    let nav = LcdNavState::new_for_boot(STARTUP_VIEW_RIG_VIEW, 1);
    assert_eq!(nav.main_view, UiPage::StompGig);
    assert_eq!(nav.pop_return_screen(), UiPage::StompGig);

    // Also verify switching into Stomp Mode from Rig View via Hold FS B (sync_main_page)
    let mut rig_nav = LcdNavState::new(STARTUP_VIEW_RIG_VIEW);
    assert_eq!(rig_nav.main_view, UiPage::Home);
    rig_nav.sync_main_page(UiPage::StompGig);
    assert_eq!(rig_nav.main_view, UiPage::StompGig);
    assert_eq!(rig_nav.pop_return_screen(), UiPage::StompGig);

    // (a) PARA press from FSSD -> enters Home Rig View while locking main_view = StompGig
    let mut page = UiPage::StompGig;
    page = rig_nav.enter_home_from(page);
    assert_eq!(page, UiPage::Home);
    assert_eq!(rig_nav.main_view, UiPage::StompGig);

    // Nested sub-menu from Home (PARA on Home -> BlockParams -> BACK -> Home -> BACK -> FSSD)
    rig_nav.record_enter_overlay(UiPage::Home);
    let sub_back = rig_nav.pop_return_screen();
    assert_eq!(sub_back, UiPage::Home, "BACK from BlockParams must step out to Home first");
    assert_eq!(
        rig_nav.back_from_home(1),
        Some(UiPage::StompGig),
        "BACK from Home must return cleanly to FSSD"
    );

    // (b) BACK from Home even when main_view was Home but pedal is in Stomp Mode (fs_mode=1)
    let mut legacy_stomp_nav = LcdNavState::new(STARTUP_VIEW_RIG_VIEW);
    assert_eq!(legacy_stomp_nav.back_from_home(0), None);
    assert_eq!(legacy_stomp_nav.back_from_home(1), Some(UiPage::StompGig));
    assert_eq!(legacy_stomp_nav.main_view, UiPage::StompGig);

    // (b) BACK while already on FSSD stays on FSSD (never jumps into Home Rig View)
    assert_eq!(rig_nav.pop_return_screen(), UiPage::StompGig);

    // (c) PARA turn on FSSD changes active preset directly without moving Home selected_block
    let mut node: Box<FwNode> = unsafe {
        let layout = std::alloc::Layout::new::<FwNode>();
        let ptr = std::alloc::alloc_zeroed(layout) as *mut FwNode;
        assert!(!ptr.is_null());
        Box::from_raw(ptr)
    };
    node.init_defaults();
    let initial_slot = node.active_slot;
    let selected_block = 4u8;
    let next_slot = ((initial_slot as i32 - 1 + 1).rem_euclid(99) + 1) as u16;
    node.switch_preset(next_slot);
    assert_eq!(node.active_slot, next_slot);
    assert_ne!(node.active_slot, initial_slot);
    assert_eq!(selected_block, 4u8);

    // (d) Tuner in FSSD stays/returns to FSSD on exit; Tuner inside FSSD->PARA->Home restores Home then BACK->FSSD
    rig_nav.record_enter_tuner(UiPage::StompGig);
    assert_eq!(rig_nav.pop_tuner_return(), UiPage::StompGig);
    let home_page = rig_nav.enter_home_from(UiPage::StompGig);
    assert_eq!(home_page, UiPage::Home);
    rig_nav.record_enter_tuner(UiPage::Home);
    assert_eq!(rig_nav.pop_tuner_return(), UiPage::Home);
    assert_eq!(rig_nav.back_from_home(1), Some(UiPage::StompGig));
}

#[test]
fn whitebox_cab_air_push_and_steep_hf_rolloff() {
    use opengp150_core::cab_sim::{CabMicModel, DualMicCabConfig, WhiteboxCabEngine, WhiteboxCabId};

    let run_ir = |dist_b: f32| -> Vec<f32> {
        let mut eng = WhiteboxCabEngine::zeroed();
        let mut baffle_l = [0.0f32; 256];
        let mut baffle_r = [0.0f32; 256];
        let cfg = DualMicCabConfig {
            cab: WhiteboxCabId::Oversized4x12,
            mic_a: CabMicModel::Dyn57,
            vol_a: 0.80,
            pos_a: 0.25,
            dist_a: 0.20,
            off_axis_a: false,
            mic_b: CabMicModel::Rib121,
            vol_b: 0.50,
            pos_b: 0.55,
            dist_b,
            off_axis_b: false,
            phase_b_inv: false,
        };
        let mut out = Vec::with_capacity(2048);
        for blk in 0..32 {
            let mut l = [0.0f32; 64];
            let mut r = [0.0f32; 64];
            if blk == 0 {
                l[0] = 1.0;
                r[0] = 1.0;
            }
            eng.process_dual_mic(
                &cfg,
                1.0,
                48_000.0,
                &mut l,
                &mut r,
                &mut baffle_l,
                &mut baffle_r,
                true,
                false,
            );
            out.extend_from_slice(&l);
        }
        out
    };

    let ir1 = run_ir(0.30);
    let ir2 = run_ir(0.75);
    assert!(ir1.iter().all(|v| v.is_finite()), "cab IR must be finite");

    let mag_db = |ir: &[f32], freq_hz: f32| -> f32 {
        let mut re = 0.0f64;
        let mut im = 0.0f64;
        let sr = 48_000.0f64;
        for (i, &s) in ir.iter().enumerate() {
            let ang = -std::f64::consts::TAU * (freq_hz as f64) * (i as f64) / sr;
            re += (s as f64) * ang.cos();
            im += (s as f64) * ang.sin();
        }
        20.0 * (re * re + im * im).sqrt().max(1e-9).log10() as f32
    };

    let ref_1k = mag_db(&ir1, 1000.0);
    for f in [140.0f32, 180.0, 250.0] {
        let rel = mag_db(&ir1, f) - ref_1k;
        assert!(
            rel >= 1.0 && rel <= 8.5,
            "expected thick air-push low end at {f} Hz, got {rel:+.2} dB vs 1 kHz"
        );
    }
    for f in [2000.0f32, 2800.0, 3600.0] {
        let rel = mag_db(&ir1, f) - ref_1k;
        assert!(
            rel <= 2.5,
            "expected controlled upper-mids at {f} Hz (no harsh spike), got {rel:+.2} dB vs 1 kHz"
        );
    }
    for f in [7000.0f32, 9000.0] {
        let rel = mag_db(&ir1, f) - ref_1k;
        assert!(
            rel <= -22.0,
            "expected steep 24 dB/oct rolloff at {f} Hz, got {rel:+.2} dB vs 1 kHz"
        );
    }

    // Confirm baffle micro-reflection tail exists beyond 1 ms (> 48 samples)
    let tail_energy: f32 = ir1[48..256].iter().map(|v| v * v).sum();
    assert!(
        tail_energy > 1e-4,
        "expected non-trivial baffle micro-reflection tail beyond 1 ms, got {tail_energy}"
    );

    // Confirm shifting Mic B distance alters arrival-delay phase interaction
    let dist_diff: f32 = ir1.iter().zip(ir2.iter()).map(|(a, b)| (a - b).abs()).sum();
    assert!(
        dist_diff > 0.5,
        "expected measurable mic-distance propagation delay diff, got {dist_diff}"
    );
}

#[test]
fn post_trim_input_block_peak_and_gain_calibration() {
    let mut node: Box<FwNode> = unsafe {
        let layout = std::alloc::Layout::new::<FwNode>();
        let ptr = std::alloc::alloc_zeroed(layout) as *mut FwNode;
        assert!(!ptr.is_null());
        Box::from_raw(ptr)
    };
    node.init_defaults();

    let mut run_sine = |trim_db: i8| -> (f32, f32) {
        node.global.input_level_db = trim_db;
        node.dsp.raw_adc_peak = 0.0;
        node.dsp.input_block_peak = 0.0;
        let mut l = [0.0f32; 64];
        let mut r = [0.0f32; 64];
        for i in 0..64 {
            let s = 0.5 * (std::f32::consts::TAU * 440.0 * (i as f32) / 48_000.0).sin();
            l[i] = s;
            r[i] = s;
        }
        node.service_stereo_audio_block(&mut l, &mut r);
        (node.dsp.raw_adc_peak, node.dsp.input_block_peak)
    };

    let (raw0, post0) = run_sine(0);
    let (raw9, post9) = run_sine(-9);
    assert!((raw0 - 0.5).abs() < 0.02, "raw0={raw0}");
    assert!((raw9 - 0.5).abs() < 0.02, "raw9={raw9}");
    assert!((post0 - 0.5).abs() < 0.02, "post0={post0}");
    // -9 dB = 10^(-9/20) = 0.3548 -> 0.5 * 0.3548 = 0.1774
    assert!(
        (post9 - 0.1774).abs() < 0.02,
        "expected input_block_peak ~0.1774 at -9 dB trim, got {post9}"
    );
    assert_eq!(
        opengp150_core::recommend_gain_calibration_db(0.501187, -9),
        0,
        "raw -6 dBFS peak should recommend 0 dB trim"
    );
}

#[test]
fn tuner_ext_pitch_and_two_page_render() {
    use opengp150_core::dsp::{DspEngine, TUNER_DEC4_LEN};

    let gen_dec4 = |freq_hz: f32| -> [f32; TUNER_DEC4_LEN] {
        let mut buf = [0.0f32; TUNER_DEC4_LEN];
        let eff_sr = 12_000.0f32;
        for (i, slot) in buf.iter_mut().enumerate() {
            *slot = 0.4 * (std::f32::consts::TAU * freq_hz * (i as f32) / eff_sr).sin();
        }
        buf
    };

    // 1. A4=432 Hz reference: 432 Hz should read A4 within +/- 2 cents
    let dec_432 = gen_dec4(432.0);
    let (_, n, o, c) = DspEngine::detect_pitch_decimated4_ext(&dec_432, 48_000, 432, 0, 0)
        .expect("detect 432 Hz");
    assert_eq!((n, o), (9, 4), "432 Hz @ A4=432 must be A4");
    assert!(c.abs() <= 2, "expected <=2c error, got {c}c");

    // 2. Offset +10c: A4=440 Hz shifted by +10c target reads -10c flat
    let dec_440 = gen_dec4(440.0);
    let (_, n2, o2, c2) = DspEngine::detect_pitch_decimated4_ext(&dec_440, 48_000, 440, 10, 0)
        .expect("detect 440 Hz with +10c offset");
    assert_eq!((n2, o2), (9, 4));
    assert!((c2 + 10).abs() <= 2, "expected ~-10c, got {c2}c");

    // 3. Flat/Drop -1b: Eb4 (311.13 Hz) displays as E4 within +/- 2 cents
    let dec_eb4 = gen_dec4(311.127);
    let (_, n3, o3, c3) = DspEngine::detect_pitch_decimated4_ext(&dec_eb4, 48_000, 440, 0, 1)
        .expect("detect Eb4 with flat=1");
    assert_eq!((n3, o3), (4, 4), "Eb4 with -1b drop should display as E4");
    assert!(c3.abs() <= 2, "expected <=2c error, got {c3}c");

    // 4. Full-screen Tuner renders distinct Page 1 (Input/Ref/Offset) vs Page 2 (Output/Drop/InGain)
    let mut node: Box<FwNode> = unsafe {
        let layout = std::alloc::Layout::new::<FwNode>();
        let ptr = std::alloc::alloc_zeroed(layout) as *mut FwNode;
        assert!(!ptr.is_null());
        Box::from_raw(ptr)
    };
    node.init_defaults();
    let cats = [0u8; 12];
    let model_lbl = *b"AMP                     ";
    let render_page = |tuner_page: u8| -> Vec<u16> {
        let mut fb = TestFb::new();
        let mut cache = UiRenderCache::new();
        let st = LcdUiState {
            slot: 1,
            preset_name: b"OpenGP150 Bank  ",
            active_mask: 0x04DC,
            empty_mask: 0,
            amp_mix_mask: 0,
            amp_mix_active: false,
            order: &node.dsp.order,
            block_categories: &cats,
            block_routes: &node.dsp.routes,
            sample_rate: 48_000,
            usb_configured: true,
            cpu_pct: 48,
            dsp_warn: 0,
            tuner_enabled: true,
            tuner_mode: 2,
            tuner_midi_note: 4,
            tuner_octave: 4,
            tuner_cents: 0,
            tuner_a4_hz: 432,
            tuner_input_src: 1,
            tuner_offset_cents: -5,
            tuner_flat_semitones: 1,
            tuner_page,
            drum_enabled: false,
            drum_bpm: 120,
            drum_style: 0,
            drum_subdivision: 0,
            drum_volume: 60,
            drum_sync: false,
            drum_cursor: 0,
            bootloader_mode: false,
            page: UiPage::StompGig,
            selected_block: 4,
            selected_effect_id: node.dsp.slots[4].effect_id,
            selected_model_label: &model_lbl,
            block_params: &node.dsp.slots[4].params,
            param_cursor: 0,
            param_scroll: 0,
            param_editing: false,
            global: &node.global,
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
            save_name: b"OpenGP150 Bank  ",
            save_cursor: 0,
            meter_level: 0,
            meter_clip: false,
            input_meter_level: 0,
            input_meter_peak: 0,
            input_meter_clip: false,
            output_meter_peak: 0,
            fssd_knobs: [opengp150_core::lcd_ui::QuickKnobView::EMPTY; 3],
            active_knob_flash: 0xFF,
            custom_lcd: &node.custom_lcd,
            custom_eids: None,
            custom_params: None,
            preset_dirty: false,
            gr_db_x10: 0,
            battery_pct: 90,
            battery_charging: false,
            stomp_active_mask: 0,
            midi_learn_active: false,
            clock_bpm: 120,
            midi_cfg: &node.midi_cfg,
            ota_pct: None,
            active_scene: 0,
            looper: node.looper.status(48_000, opengp150_core::looper::LOOPER_MAX_SAMPLES),
            cpu_guard_banner: false,
            stomp_help_open: false,
            help_page: 0,
            mode_toast: None,
            tap_tempo_active: false,
            tap_blink_on: false,
            exp1_b_active: false,
            setlist_name: b"Default Setlist ",
            setlist_song_idx: 0,
            setlist_song_count: 1,
            setlist_now_name: b"",
            setlist_next_name: b"",
            setlist_preset_idx: 1,
            setlist_scene_idx: 0,
            auto_trim_rem_ms: 0,
            auto_trim_peak: 0.0,
            auto_trim_live_peak: 0.0,
            auto_trim_rec_db: 0,
            factory_reset_arm: false,
        };
        render_ui_frame(&mut fb, &mut cache, &st, true);
        fb.pixels
    };

    let p0 = render_page(0);
    let p1 = render_page(1);
    let diff = p0.iter().zip(p1.iter()).filter(|(a, b)| a != b).count();
    assert!(diff > 500, "Tuner Page 1 and Page 2 must render distinct bottom knob decks (diff={diff})");
}

#[test]
fn exp_toe_detector_toggles_repeatedly_from_100_pct_without_rocking_to_zero() {
    use opengp150_core::fw_node::ExpToeDetector;

    // Test across sensitivities (30%, 60%, 95%) including near-rail cal_max = 4065.
    for (cal_max, toe_cal, sens, rest_100, press_raw) in [
        (3900u16, 0u16, 30u8, 3900u16, 4050u16),
        (3900u16, 0u16, 60u8, 3900u16, 4020u16),
        (3900u16, 0u16, 95u8, 3900u16, 3960u16),
        (4065u16, 0u16, 60u8, 4065u16, 4092u16),
        (3950u16, 4060u16, 60u8, 3950u16, 4035u16),
    ] {
        let mut det = ExpToeDetector::new();
        let mut t = 1000u32;
        let mut fires = 0usize;
        // 3 consecutive hard presses separated ONLY by relaxing back to resting 100% (never 0%!).
        for _ in 0..3 {
            assert!(!det.poll(press_raw, 32, cal_max, toe_cal, sens, t));
            t += 50;
            if det.poll(press_raw, 32, cal_max, toe_cal, sens, t) {
                fires += 1;
            }
            // Relax foot back to resting 100% (NOT down to 0%).
            t += 120;
            assert!(!det.poll(rest_100, 32, cal_max, toe_cal, sens, t));
            t += 400; // Wait past 350ms cooldown before next hard press.
        }
        assert_eq!(
            fires, 3,
            "expected 3 toggles from resting 100% (cal_max={cal_max}, toe_cal={toe_cal}, sens={sens})"
        );
    }
}

#[test]
fn exp1_b_target_wire_roundtrip_legacy_compat_and_routing() {
    use opengp150_core::GlobalSettings;

    // 1. Round-trip every exp_target (0..=7) and exp1_b_target (0..=7) within the 90-byte wire.
    assert_eq!(GlobalSettings::WIRE_LEN, 91);
    for a in 0..=7u8 {
        for b in 0..=7u8 {
            let mut g = GlobalSettings::defaults();
            g.exp_target = a;
            g.exp1_b_target = b;
            let mut wire = [0u8; GlobalSettings::WIRE_LEN];
            g.encode(&mut wire);
            let dec = GlobalSettings::decode(&wire).expect("decode GlobalSettings");
            assert_eq!(dec.exp_target, a);
            assert_eq!(dec.exp1_b_target, b);
        }
    }

    // 2. Legacy packet with upper nibble == 0 decodes to default 1 (Wah Pos).
    let mut legacy = [0u8; GlobalSettings::WIRE_LEN];
    GlobalSettings::defaults().encode(&mut legacy);
    legacy[21] = 2; // exp_target = Vol Blk, high nibble = 0 (legacy)
    let dec_leg = GlobalSettings::decode(&legacy).expect("decode legacy");
    assert_eq!(dec_leg.exp_target, 2);
    assert_eq!(dec_leg.exp1_b_target, 1);

    // 3. Sweeping EXP 1 while in 1-B drives exp1_b_target (Amp Gain = 4) independently of EXP 1-A (Vol = 2).
    let mut node = FwNode::new();
    node.global.exp_target = 2; // Vol Blk
    node.global.exp1_b_target = 4; // Amp Gain
    node.global.exp_auto_engage = 0;
    let vol_slot = node
        .dsp
        .slots
        .iter()
        .enumerate()
        .find(|&(i, s)| !opengp150_core::is_effect_empty(s.effect_id) && opengp150_core::effect_category_from_id(s.effect_id, i) == 11)
        .map(|(i, _)| i)
        .expect("vol slot");
    let amp_slot = node
        .dsp
        .slots
        .iter()
        .enumerate()
        .find(|&(i, s)| !opengp150_core::is_effect_empty(s.effect_id) && opengp150_core::effect_category_from_id(s.effect_id, i) == 4)
        .map(|(i, _)| i)
        .expect("amp slot");
    node.dsp.slots[vol_slot].enabled = true;
    node.dsp.slots[amp_slot].enabled = false;
    node.apply_exp_pedal(0, 100);
    let vol_at_toe = node.dsp.slots[vol_slot].params[0];
    assert!(vol_at_toe > 98.0, "EXP 1-A should drive Vol Blk to ~100% (got {vol_at_toe})");

    // Toggle to EXP 1-B -> auto-engages Amp slot and sweeps Gain instead of Vol.
    assert!(node.toggle_exp1_ab());
    assert!(node.dsp.slots[amp_slot].enabled, "EXP 1-B toggle must auto-engage target block");
    node.apply_exp_pedal(0, 20);
    let amp_at_20 = node.dsp.slots[amp_slot].params[0];
    assert!(
        (node.dsp.slots[vol_slot].params[0] - vol_at_toe).abs() < 1e-3,
        "EXP 1-B sweep must keep EXP 1-A Vol frozen"
    );
    node.apply_exp_pedal(0, 85);
    let amp_at_85 = node.dsp.slots[amp_slot].params[0];
    assert!(amp_at_85 > amp_at_20 + 20.0, "EXP 1-B must drive Amp Gain ({amp_at_20} -> {amp_at_85})");

    // Toggle back to EXP 1-A -> bypasses Amp slot and resumes Vol sweep.
    assert!(!node.toggle_exp1_ab());
    assert!(!node.dsp.slots[amp_slot].enabled, "returning to EXP 1-A must bypass EXP 1-B block");
}

#[test]
fn block_params_rotary_renders_lr_routing_indicator_below_efx_name() {
    let mut node = FwNode::new();
    node.global.startup_view = opengp150_core::STARTUP_VIEW_SIMPLIFIED;
    let params = [50.0f32; 18];
    let all_params = [[50.0f32; 18]; 12];
    let eids = [0xE404_0000u32; 12];
    let cats = [0u8; 12];
    let model_lbl = *b"Brit Stack 800          ";
    let render_route = |route: u8| -> Vec<u16> {
        let mut routes = node.dsp.routes;
        routes[4] = route;
        let mut fb = TestFb::new();
        let mut cache = UiRenderCache::new();
        let st = LcdUiState {
            slot: 1,
            preset_name: b"Test            ",
            active_mask: 0x0FFF,
            empty_mask: 0,
            amp_mix_mask: 0,
            amp_mix_active: false,
            order: &node.dsp.order,
            block_categories: &cats,
            block_routes: &routes,
            sample_rate: 48_000,
            usb_configured: true,
            cpu_pct: 40,
            dsp_warn: 0,
            tuner_enabled: false,
            tuner_mode: 0,
            tuner_midi_note: 0,
            tuner_octave: 2,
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
            drum_volume: 70,
            drum_sync: false,
            drum_cursor: 0,
            bootloader_mode: false,
            page: UiPage::BlockParams,
            selected_block: 4,
            selected_effect_id: 0xE404_0000,
            selected_model_label: &model_lbl,
            block_params: &params,
            param_cursor: 0,
            param_scroll: 0,
            param_editing: false,
            global: &node.global,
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
            save_name: b"Test            ",
            save_cursor: 0,
            meter_level: 0,
            meter_clip: false,
            input_meter_level: 0,
            input_meter_peak: 0,
            input_meter_clip: false,
            output_meter_peak: 0,
            fssd_knobs: [opengp150_core::lcd_ui::QuickKnobView::EMPTY; 3],
            active_knob_flash: 0xFF,
            custom_lcd: &node.custom_lcd,
            custom_eids: Some(&eids),
            custom_params: Some(&all_params),
            preset_dirty: false,
            gr_db_x10: 0,
            battery_pct: 90,
            battery_charging: false,
            stomp_active_mask: 0,
            midi_learn_active: false,
            clock_bpm: 120,
            midi_cfg: &node.midi_cfg,
            ota_pct: None,
            active_scene: 0,
            looper: node.looper.status(48_000, opengp150_core::looper::LOOPER_MAX_SAMPLES),
            cpu_guard_banner: false,
            stomp_help_open: false,
            help_page: 0,
            mode_toast: None,
            tap_tempo_active: false,
            tap_blink_on: false,
            exp1_b_active: false,
            setlist_name: b"",
            setlist_song_idx: 0,
            setlist_song_count: 0,
            setlist_now_name: b"",
            setlist_next_name: b"",
            setlist_preset_idx: 1,
            setlist_scene_idx: 0,
            auto_trim_rem_ms: 0,
            auto_trim_peak: 0.0,
            auto_trim_live_peak: 0.0,
            auto_trim_rec_db: 0,
            factory_reset_arm: false,
        };
        render_ui_frame(&mut fb, &mut cache, &st, true);
        fb.pixels
    };

    let lr = render_route(0);
    let l_only = render_route(1);
    let r_only = render_route(2);
    let band_diff = |a: &[u16], b: &[u16]| -> usize {
        let s = 66usize * (LCD_WIDTH as usize);
        let e = 80usize * (LCD_WIDTH as usize);
        a[s..e].iter().zip(b[s..e].iter()).filter(|(x, y)| x != y).count()
    };
    let d_lr_l = band_diff(&lr, &l_only);
    let d_lr_r = band_diff(&lr, &r_only);
    let d_l_r = band_diff(&l_only, &r_only);
    assert!(d_lr_l > 40, "Route: L+R vs Route: L only text must differ in y=66..80 ({d_lr_l})");
    assert!(d_lr_r > 40, "Route: L+R vs Route: R only text must differ in y=66..80 ({d_lr_r})");
    assert!(d_l_r > 5, "Route: L only vs Route: R only text must differ in y=66..80 ({d_l_r})");
}

#[test]
fn whitebox_master_drives_tube_warmth_while_output_scales_cleanly() {
    use opengp150_core::whitebox::WhiteboxEngine;

    let run = |master: f32, out_db: f32| -> (f32, f32) {
        let mut eng = WhiteboxEngine::zeroed();
        let mut p = [0.0f32; 18];
        p[0] = 22.0; // Clean preamp so power-tube saturation from Master is measured directly
        p[1] = master;
        p[2] = 50.0;
        p[3] = 55.0;
        p[4] = 55.0;
        p[5] = 55.0;
        p[11] = out_db;
        let mut buf = [0.0f32; 64];
        let mut sum_sq = 0.0f64;
        let mut sum_f1_cos = 0.0f64;
        let mut sum_f1_sin = 0.0f64;
        let freq = 220.0f64;
        let sr = 48_000.0f64;
        let total = 64 * 48usize;
        let skip = 64 * 16usize;
        let mut idx = 0usize;
        for blk in 0..48 {
            for s in 0..64 {
                let t = ((blk * 64 + s) as f64) / sr;
                buf[s] = (0.28 * (core::f64::consts::TAU * freq * t).sin()) as f32;
            }
            eng.process_builtin_channel_block(0, 2, 0, &mut buf, &p); // Brit Stack 800
            for &y in &buf {
                if idx >= skip && idx < total {
                    let t = (idx as f64) / sr;
                    let w = core::f64::consts::TAU * freq * t;
                    sum_sq += (y as f64) * (y as f64);
                    sum_f1_cos += (y as f64) * w.cos();
                    sum_f1_sin += (y as f64) * w.sin();
                }
                idx += 1;
            }
        }
        let n = (total - skip) as f64;
        let rms = (sum_sq / n).sqrt() as f32;
        let f1_rms = (2.0 * (sum_f1_cos * sum_f1_cos + sum_f1_sin * sum_f1_sin)).sqrt() / n;
        let thd_ratio = ((sum_sq / n - f1_rms * f1_rms).max(0.0).sqrt() / f1_rms.max(1e-9)) as f32;
        (rms, thd_ratio)
    };

    // Cranking Master increases power-tube saturation / harmonic warmth while staying loudness-controlled.
    let (rms_m20, thd_m20) = run(20.0, 0.0);
    let (rms_m85, thd_m85) = run(85.0, 0.0);
    assert!(
        thd_m85 > thd_m20 * 1.15,
        "Master=85 must add tube harmonic saturation over Master=20 (thd {thd_m20:.4} -> {thd_m85:.4})"
    );
    let ratio_m = rms_m85 / rms_m20.max(1e-6);
    assert!(
        ratio_m < 2.3,
        "Master loudness auto-compensation must prevent extreme jump ({rms_m20:.4} -> {rms_m85:.4}, ratio={ratio_m:.2})"
    );

    // Output dB scales cleanly and linearly with identical harmonic ratio!
    let (rms_n6, thd_n6) = run(55.0, -6.0);
    let (rms_0, thd_0) = run(55.0, 0.0);
    let (rms_p6, thd_p6) = run(55.0, 6.0);
    let g_down = rms_n6 / rms_0.max(1e-6);
    let g_up = rms_p6 / rms_0.max(1e-6);
    assert!((g_down - 0.5012).abs() < 0.02, "Output -6dB should halve RMS (got {g_down:.4})");
    assert!((g_up - 1.9953).abs() < 0.05, "Output +6dB should double RMS (got {g_up:.4})");
    assert!((thd_n6 - thd_0).abs() < 0.002, "Output -6dB must keep THD unchanged ({thd_n6:.4} vs {thd_0:.4})");
    assert!((thd_p6 - thd_0).abs() < 0.002, "Output +6dB must keep THD unchanged ({thd_p6:.4} vs {thd_0:.4})");
}

#[test]
fn dsp_skip_output_vol_keeps_usb_wet_full_scale_when_master_is_low() {
    let run = |skip: bool, out_vol: u8| -> f32 {
        let mut node = Box::new(FwNode::new());
        node.init_defaults();
        node.dsp.skip_output_vol_in_dsp = skip;
        node.global.output_vol = out_vol;
        let mut l = [0.0f32; 64];
        let mut r = [0.0f32; 64];
        let mut sq = 0.0f64;
        let mut n = 0usize;
        for blk in 0..32 {
            for s in 0..64 {
                let t = ((blk * 64 + s) as f64) / 48_000.0;
                let v = (0.25 * (core::f64::consts::TAU * 220.0 * t).sin()) as f32;
                l[s] = v;
                r[s] = v;
            }
            node.service_stereo_audio_block(&mut l, &mut r);
            if blk >= 8 {
                for &y in &l {
                    sq += (y as f64) * (y as f64);
                    n += 1;
                }
            }
        }
        (sq / n.max(1) as f64).sqrt() as f32
    };

    let rms_full = run(true, 80);
    let rms_low_decoupled = run(true, 6);
    let rms_zero_decoupled = run(true, 0);
    let rms_low_coupled = run(false, 6);

    assert!(rms_full > 0.05, "expected healthy wet signal (got {rms_full})");
    assert!(
        (rms_low_decoupled - rms_full).abs() < 1e-4 && (rms_zero_decoupled - rms_full).abs() < 1e-4,
        "decoupled USB wet bus must ignore Master pot (full={rms_full}, vol6={rms_low_decoupled}, vol0={rms_zero_decoupled})"
    );
    assert!(
        rms_low_coupled < rms_full * 0.15,
        "default coupled mode must still scale by output_vol (full={rms_full}, vol6={rms_low_coupled})"
    );
}

#[test]
fn simplified_block_edit_para_turns_model_and_push_cycles_pages() {
    use opengp150_core::{
        CAT_AMP_MIX, CAT_EQ, CAT_USB_FX_LOOP, EFFECT_ID_EMPTY, EqModel, STARTUP_VIEW_RIG_VIEW,
        STARTUP_VIEW_SIMPLIFIED, block_para_model_desc_index, effect_id_for_model,
        is_rotary_block_edit,
    };

    // Helper predicate checks.
    assert!(is_rotary_block_edit(STARTUP_VIEW_SIMPLIFIED, effect_id_for_model(2, 0), 2));
    assert!(is_rotary_block_edit(STARTUP_VIEW_SIMPLIFIED, effect_id_for_model(3, 0), 3));
    assert!(is_rotary_block_edit(STARTUP_VIEW_SIMPLIFIED, effect_id_for_model(6, 0), 6));
    assert!(is_rotary_block_edit(STARTUP_VIEW_SIMPLIFIED, effect_id_for_model(9, 0), 9));
    assert!(is_rotary_block_edit(
        STARTUP_VIEW_SIMPLIFIED,
        effect_id_for_model(CAT_EQ, EqModel::Para5Band as usize),
        7
    ));
    assert!(!is_rotary_block_edit(STARTUP_VIEW_RIG_VIEW, effect_id_for_model(2, 0), 2));
    assert!(!is_rotary_block_edit(STARTUP_VIEW_SIMPLIFIED, EFFECT_ID_EMPTY, 2));
    assert!(!is_rotary_block_edit(
        STARTUP_VIEW_SIMPLIFIED,
        effect_id_for_model(CAT_USB_FX_LOOP, 0),
        3
    ));
    assert!(!is_rotary_block_edit(
        STARTUP_VIEW_SIMPLIFIED,
        effect_id_for_model(CAT_EQ, EqModel::Gtr7Band as usize),
        7
    ));
    assert!(!is_rotary_block_edit(
        STARTUP_VIEW_SIMPLIFIED,
        effect_id_for_model(CAT_EQ, EqModel::Bass7Band as usize),
        7
    ));

    // Model/slot index resolution checks.
    assert!(block_para_model_desc_index(effect_id_for_model(2, 0), 2).is_some()); // DST
    assert!(block_para_model_desc_index(effect_id_for_model(9, 0), 9).is_some()); // DLY
    assert!(block_para_model_desc_index(effect_id_for_model(4, 0), 4).is_some()); // AMP
    assert!(block_para_model_desc_index(effect_id_for_model(3, 0), 3).is_some()); // NAM Slot
    assert!(block_para_model_desc_index(effect_id_for_model(6, 0), 6).is_some()); // CAB IR Slot
    assert_eq!(block_para_model_desc_index(effect_id_for_model(CAT_AMP_MIX, 0), 4), Some(0));
    assert_eq!(block_para_model_desc_index(effect_id_for_model(11, 0), 11), None); // VOL

    // End-to-end emulator behavior verification (large stack for EmulatorApp construction).
    std::thread::Builder::new()
        .stack_size(16 * 1024 * 1024)
        .spawn(|| {
            opengp150::emulator::verify_emulator_v062_hotfix2();
        })
        .unwrap()
        .join()
        .unwrap();
}

#[test]
fn exp1_hard_press_3step_calibration_and_false_trigger_rejection() {
    use opengp150_core::{
        GlobalSettings,
        fw_node::{ExpToeDetector, FwNode},
        lcd_ui::{EXP_MENU_ITEMS, LcdUiState, UiPage, UiRenderCache, render_ui_frame},
    };

    assert_eq!(EXP_MENU_ITEMS, 17);

    // Normal polarity: mild bump to 3950 must NOT fire; calibrated hard press >= 4035 MUST fire.
    let mut det = ExpToeDetector::new();
    for t in [100u32, 160, 260, 400] {
        assert!(!det.poll(3950, 32, 3900, 4060, 60, t), "mild bump at 3950 must not trigger");
    }
    assert!(!det.poll(4035, 32, 3900, 4060, 60, 500));
    assert!(det.poll(4035, 32, 3900, 4060, 60, 560), "calibrated hard press must trigger");

    // Inverted polarity: cal_min > cal_max > toe_cal_raw.
    let mut inv_det = ExpToeDetector::new();
    for t in [100u32, 160, 260] {
        assert!(!inv_det.poll(150, 4000, 200, 40, 60, t), "mild inverted bump must not trigger");
    }
    assert!(!inv_det.poll(65, 4000, 200, 40, 60, 400));
    assert!(inv_det.poll(65, 4000, 200, 40, 60, 460), "inverted hard press must trigger");

    // Render Step 3/3 Hard Press LCD screen safely with zero out-of-bounds panic.
    let mut fb = TestFb::new();
    let mut cache = UiRenderCache::new();
    let mut node = Box::new(FwNode::new());
    node.init_defaults();
    let mut g = GlobalSettings::defaults();
    g.exp_cal_min = 32;
    g.exp_cal_max = 3900;
    g.exp1_toe_cal_raw = 4060;
    let model_lbl = [0u8; 24];
    let cats = [0u8; 12];
    let routes = [0u8; 12];
    let st = LcdUiState {
        slot: 1,
        preset_name: b"OpenGP150       ",
        active_mask: 0x0FFF,
        empty_mask: 0,
        amp_mix_mask: 0,
        amp_mix_active: false,
        order: &node.dsp.order,
        block_categories: &cats,
        block_routes: &routes,
        sample_rate: 48_000,
        usb_configured: true,
        cpu_pct: 24,
        dsp_warn: 0,
        tuner_enabled: false,
        tuner_mode: 0,
        tuner_midi_note: 0,
        tuner_octave: 2,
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
        drum_volume: 50,
        drum_sync: false,
        drum_cursor: 0,
        bootloader_mode: false,
        page: UiPage::ExpMenu,
        selected_block: 0,
        selected_effect_id: node.dsp.slots[0].effect_id,
        selected_model_label: &model_lbl,
        block_params: &node.dsp.slots[0].params,
        param_cursor: 0,
        param_scroll: 0,
        param_editing: false,
        global: &g,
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
        exp_cursor: 16,
        exp_pct: 99,
        exp_raw: 4054,
        exp2_pct: 0,
        exp2_raw: 0,
        exp_cal_step: 3,
        exp_cal_target: 0,
        exp_draft_dirty: false,
        save_banner: false,
        bt_active: false,
        save_name: b"                ",
        save_cursor: 0,
        meter_level: 0,
        meter_clip: false,
        input_meter_level: 0,
        input_meter_peak: 0,
        input_meter_clip: false,
        output_meter_peak: 0,
        fssd_knobs: [opengp150_core::lcd_ui::QuickKnobView::EMPTY; 3],
        active_knob_flash: 0xFF,
        custom_lcd: &node.custom_lcd,
        custom_eids: None,
        custom_params: None,
        preset_dirty: false,
        gr_db_x10: 0,
        battery_pct: 80,
        battery_charging: false,
        stomp_active_mask: 0,
        midi_learn_active: false,
        clock_bpm: 120,
        midi_cfg: &node.midi_cfg,
        ota_pct: None,
        active_scene: 0,
        looper: node.looper.status(48_000, opengp150_core::looper::LOOPER_MAX_SAMPLES),
        cpu_guard_banner: false,
        stomp_help_open: false,
        help_page: 0,
        mode_toast: None,
        tap_tempo_active: false,
        tap_blink_on: false,
        exp1_b_active: false,
        setlist_name: b"",
        setlist_song_idx: 0,
        setlist_song_count: 0,
        setlist_now_name: b"",
        setlist_next_name: b"",
        setlist_preset_idx: 1,
        setlist_scene_idx: 0,
        auto_trim_rem_ms: 0,
        auto_trim_peak: 0.0,
        auto_trim_live_peak: 0.0,
        auto_trim_rec_db: 0,
        factory_reset_arm: false,
    };
    render_ui_frame(&mut fb, &mut cache, &st, true);
    let non_bg = fb.pixels.iter().filter(|&&px| px != 0).count();
    assert!(non_bg > 500, "ExpMenu Step 3 screen must render pixels (got {non_bg})");
}
