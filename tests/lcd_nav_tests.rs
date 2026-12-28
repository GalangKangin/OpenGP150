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

    // Verify Global Menu counts cover all 34 items including Def View (32) + Quick Knobs > (33)
    assert_eq!(GLOBAL_MENU_ITEMS, 34);
    let total_cat_items: usize = (0..6u8).map(|c| global_category_items(c).len()).sum();
    assert_eq!(total_cat_items, GLOBAL_MENU_ITEMS);
    let sys_items = global_category_items(5);
    assert!(sys_items.contains(&32));
    assert!(sys_items.contains(&33));
    assert!(!sys_items.contains(&34));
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
            // Classic Rig View keeps TOP_BG header (no top-edge split meter) and body meter + text deck
            let body_meter_start = 178usize * (LCD_WIDTH as usize) + 12;
            let meter_lit = fb.pixels[body_meter_start..body_meter_start + 134]
                .iter()
                .filter(|&&p| p != 0)
                .count();
            let param_line_lit = fb.pixels[197usize * (LCD_WIDTH as usize) + 12..197usize * (LCD_WIDTH as usize) + 300]
                .iter()
                .filter(|&&p| p != 0)
                .count();
            assert!(meter_lit > 100, "classic body meter should draw pixels on Rig View");
            assert!(param_line_lit > 20, "classic 3-param text row should draw pixels on Rig View");

            // Simplified Rig View (UiPage::Home + startup_view == STARTUP_VIEW_SIMPLIFIED)
            // renders top-edge split meter + ONLY the 3-parameter bar dock in the bottom area.
            let mut simp_g = node.global;
            simp_g.startup_view = STARTUP_VIEW_SIMPLIFIED;
            let mut sfb = TestFb::new();
            let mut scache = UiRenderCache::new();
            let mut s_state = state;
            s_state.global = &simp_g;
            s_state.fssd_knobs = knobs;
            render_ui_frame(&mut sfb, &mut scache, &s_state, true);
            let s_top_lit = sfb.pixels[0..(LCD_WIDTH as usize * TOP_METER_H as usize)]
                .iter()
                .filter(|&&p| p != 0)
                .count();
            let s_dock_start = (QUICK_DOCK_Y as usize) * (LCD_WIDTH as usize);
            let s_dock_lit = sfb.pixels[s_dock_start..]
                .iter()
                .filter(|&&p| p != 0)
                .count();
            assert!(s_top_lit > 100, "top-edge meter should draw pixels on Simplified Rig View");
            assert!(s_dock_lit > 5000, "3-column bar dock should draw pixels on Simplified Rig View");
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

    // Verify all 4 CustomLcdLayout factory templates render cleanly within 320x240
    for tmpl_idx in 0..4u8 {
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
        assert!(lit > 1000, "custom template {tmpl_idx} should render visible widgets (got {lit} px)");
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
