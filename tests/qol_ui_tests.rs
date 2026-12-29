// SPDX-License-Identifier: GPL-3.0-only
// OpenGP150 — Desktop Suite QoL, Stability, Persistence & Malformed-Input Regression Tests.

use opengp150::model::{
    ParamUnit, Preset, parse_whitebox_netlist_text, prepare_ir_wav, prepare_nam_a2_lite,
    prepare_whitebox_effect,
};
use opengp150::ogp_bundle::{OgpBundle, OgpSharePayload};
use opengp150::ui::{
    DesktopPrefs, STARTUP_VIEW_OPTIONS, ThemeKind, UI_TRANSITION_SECS, block_color, clamp_ui_scale,
    ease_out_cubic_bezier, import_custom_lcd_json, mix_color32, parse_knob_input,
    should_defer_remote_poll, step_preset_slot, wcag_contrast_fg, wcag_contrast_ratio,
};

#[test]
fn desktop_prefs_roundtrip_sanitization_and_corrupt_json_fallback() {
    let prefs = DesktopPrefs {
        ui_scale: 1.25,
        theme: ThemeKind::DaylightLab.id().to_string(),
        workspace_view: "inspector".to_string(),
        system_tab: "ctrl_map".to_string(),
        show_sidebar: false,
        midi_view_visual: false,
        ir_taps: 2048,
        sample_rate: 44_100,
        global_filter_idx: 3,
        global_collapsed: [true, false, true, false, true, false],
        last_dir: Some("/tmp/ogp_test_dir".to_string()),
    };

    let tmp_path = std::env::temp_dir().join("opengp150_qol_prefs_test.json");
    prefs.save_to_path(&tmp_path).expect("save prefs to disk");
    let loaded = DesktopPrefs::load_from_path(&tmp_path);
    let _ = std::fs::remove_file(&tmp_path);
    assert_eq!(loaded, prefs);

    // Out-of-bounds & invalid fields must sanitize cleanly without panic.
    let dirty = DesktopPrefs {
        ui_scale: f32::NAN,
        theme: "nonexistent".to_string(),
        workspace_view: "bogus".to_string(),
        system_tab: "bogus".to_string(),
        show_sidebar: true,
        midi_view_visual: true,
        ir_taps: 777,
        sample_rate: 96_000,
        global_filter_idx: 99,
        global_collapsed: [false; 6],
        last_dir: None,
    }
    .sanitized();
    assert_eq!(dirty.ui_scale, 1.0);
    assert_eq!(dirty.theme, ThemeKind::DarkStudio.id());
    assert_eq!(dirty.workspace_view, "rig");
    assert_eq!(dirty.system_tab, "global");
    assert_eq!(dirty.ir_taps, 1024);
    assert_eq!(dirty.sample_rate, 48_000);
    assert_eq!(dirty.global_filter_idx, 5);
    assert_eq!(clamp_ui_scale(0.10), 0.80);
    assert_eq!(clamp_ui_scale(4.50), 1.50);

    // Malformed / truncated JSON must fall back cleanly to defaults.
    let fallback = DesktopPrefs::from_json_or_default("{not valid json!!!");
    assert_eq!(fallback, DesktopPrefs::default());
}

#[test]
fn theme_registry_includes_light_and_dark_themes_with_unique_ids() {
    let mut ids = std::collections::BTreeSet::new();
    let mut light_count = 0usize;
    let mut dark_count = 0usize;
    for tk in ThemeKind::ALL {
        assert!(ids.insert(tk.id()), "duplicate theme id: {}", tk.id());
        assert_eq!(ThemeKind::from_id(tk.id()), tk);
        if tk.is_light() {
            light_count += 1;
        } else {
            dark_count += 1;
        }
    }
    assert!(light_count >= 1, "Desktop Suite must provide at least one light theme");
    assert!(dark_count >= 3, "Desktop Suite must provide dark/accent themes");
}

#[test]
fn stale_poll_guard_blocks_snapback_during_active_drags_and_recent_edits() {
    assert!(should_defer_remote_poll(true, false, None, None));
    assert!(should_defer_remote_poll(false, true, None, None));
    assert!(should_defer_remote_poll(false, false, Some(250), None));
    assert!(should_defer_remote_poll(false, false, None, Some(600)));
    assert!(!should_defer_remote_poll(false, false, Some(900), Some(1200)));
    assert!(!should_defer_remote_poll(false, false, None, None));
}

#[test]
fn preset_step_shortcuts_and_knob_input_parsing() {
    assert_eq!(step_preset_slot(1, -1), 1);
    assert_eq!(step_preset_slot(1, 1), 2);
    assert_eq!(step_preset_slot(42, -1), 41);
    assert_eq!(step_preset_slot(99, 1), 99);
    assert_eq!(step_preset_slot(199, 1), 99);

    assert_eq!(parse_knob_input("2.5 kHz", 20.0, 20000.0, ParamUnit::Hz), Some(2500.0));
    assert_eq!(parse_knob_input("-6.0 dB", -12.0, 12.0, ParamUnit::Db), Some(-6.0));
    assert_eq!(parse_knob_input("0.5 s", 10.0, 2000.0, ParamUnit::Ms), Some(500.0));
    assert_eq!(parse_knob_input("not-a-number", 0.0, 100.0, ParamUnit::Plain), None);
    assert_eq!(parse_knob_input("NaN", 0.0, 100.0, ParamUnit::Plain), None);
    assert_eq!(parse_knob_input("inf", 0.0, 100.0, ParamUnit::Plain), None);
}

#[test]
fn malformed_nam_wav_ogp_amp_and_custom_lcd_inputs_never_panic() {
    let garbage: &[&[u8]] = &[
        b"",
        b"\x00\x01\x02\x03",
        b"RIFF\x10\x00\x00\x00WAVEfmt ",
        b"OWBX\x01\x00\x00\x00short",
        b"{\"architecture\":\"WaveNet\",\"config\":null}",
        b"not valid anything at all {{{",
    ];

    for &buf in garbage {
        assert!(prepare_nam_a2_lite(buf).is_err(), "malformed .nam must error cleanly");
        assert!(prepare_ir_wav(buf, 48_000).is_err(), "malformed .wav must error cleanly");
        assert!(Preset::parse(buf).is_err(), "malformed preset binary must error cleanly");
        // Whitebox parser accepts valid JSON objects with default fallbacks; non-JSON garbage must error cleanly without panic.
        let wb = prepare_whitebox_effect(buf);
        if !buf.starts_with(b"{") {
            assert!(wb.is_err(), "malformed non-JSON .amp/.wbx must error cleanly");
        } else if let Ok(owbx) = wb {
            assert_eq!(owbx.len(), opengp150_core::whitebox::OWBX_WIRE_LEN);
        }
    }

    for bad_txt in ["", "   \n# only comments", "[unknown_section]\nfoo = 1", "broken_line_no_eq"] {
        assert!(parse_whitebox_netlist_text(bad_txt).is_err());
        assert!(OgpBundle::from_json(bad_txt).is_err());
        assert!(OgpSharePayload::decode_share_code(bad_txt).is_err());
        assert!(import_custom_lcd_json(bad_txt).is_err());
    }
    assert!(OgpSharePayload::decode_share_code("OGP1:!!!invalid_base64!!!").is_err());
}

#[test]
fn desktop_ui_regression_no_tofu_arrows_and_no_rgb_leaks_in_audited_sections() {
    let ui_src = include_str!("../src/ui.rs");
    assert!(
        !ui_src.contains("let arrow = if *collapsed { \"▸\" } else { \"▾\" };"),
        "Global block card must use vector triangles instead of tofu ▸/▾ glyphs"
    );
    assert!(
        ui_src.contains("fn render_ogp_share_modal"),
        "OGP1 share code must use floating modal window instead of clipped sidebar box"
    );
    assert!(
        ui_src.contains("id_salt(\"module_deck_scroll\")"),
        "Module deck must scroll vertically on compact 920x660 viewports"
    );
    assert!(
        ui_src.contains("id_salt(\"vault_outer_scroll\")"),
        "Vault tab must scroll vertically so Custom FX slots never clip"
    );
}

#[test]
fn eased_cubic_bezier_and_matte_knob_segmented_design_tokens() {
    // Verify transition duration sits inside the 140..=220 ms studio window.
    assert!((0.14..=0.22).contains(&UI_TRANSITION_SECS));

    // Verify exact cubic-bezier(0.22, 1.0, 0.36, 1.0) endpoints, monotonicity, and fast-out curve.
    assert_eq!(ease_out_cubic_bezier(-0.5), 0.0);
    assert_eq!(ease_out_cubic_bezier(0.0), 0.0);
    assert_eq!(ease_out_cubic_bezier(1.0), 1.0);
    assert_eq!(ease_out_cubic_bezier(2.0), 1.0);
    assert_eq!(ease_out_cubic_bezier(f32::NAN), 1.0);

    let mut prev = 0.0_f32;
    for step in 1..=20 {
        let t = (step as f32) / 20.0;
        let y = ease_out_cubic_bezier(t);
        assert!(y >= prev - 1e-5, "bezier must be monotonic at t={t}: {y} < {prev}");
        assert!((0.0..=1.0).contains(&y), "bezier out of range at t={t}: {y}");
        prev = y;
    }
    // Fast-out characteristic: at t=0.25, eased progress is well ahead of linear 0.25.
    let y25 = ease_out_cubic_bezier(0.25);
    assert!(y25 > 0.55, "cubic-bezier(0.22, 1, 0.36, 1) must be fast-out at t=0.25, got {y25}");

    let ui_src = include_str!("../src/ui.rs");
    assert!(
        ui_src.contains("fn draw_arc_rounded("),
        "rotary_knob must use rounded-cap anti-aliased arc geometry"
    );
    assert!(
        ui_src.contains("fn segmented_control<T: Copy + PartialEq>("),
        "discrete choices must share connected segmented_control"
    );
    assert!(
        ui_src.contains("OPENGP150_REDUCED_MOTION"),
        "eased UI transitions must honor reduced-motion preference"
    );
    assert!(
        !ui_src.contains("painter.line_segment([center, tip]"),
        "rotary_knob must replace legacy diagonal stick needle with minimal radial dot"
    );
}

#[test]
fn wcag_contrast_fg_meets_aa_across_all_themes_and_stomp_tints() {
    for tk in ThemeKind::ALL {
        // Test representative tile/accent colors across all 14 effect categories
        for cat in 0..=13usize {
            let eid = opengp150_core::default_effect_id_for_category(cat);
            let bc = block_color(eid, cat.min(11));
            let fg = wcag_contrast_fg(bc);
            let ratio = wcag_contrast_ratio(bc, fg);
            assert!(
                ratio >= 4.5,
                "theme {:?} cat {cat} solid block color contrast {ratio:.2} < 4.5",
                tk
            );
            let base = if tk.is_light() {
                eframe::egui::Color32::from_rgb(255, 255, 255)
            } else {
                eframe::egui::Color32::from_rgb(28, 33, 41)
            };
            let tint = mix_color32(base, bc, 0.28);
            let tfg = wcag_contrast_fg(tint);
            let tr = wcag_contrast_ratio(tint, tfg);
            assert!(
                tr >= 4.5,
                "theme {:?} cat {cat} tinted tile contrast {tr:.2} < 4.5",
                tk
            );
        }
    }
}

#[test]
fn startup_view_options_renamed_original_and_ordered_simplified_first() {
    assert_eq!(
        STARTUP_VIEW_OPTIONS,
        [
            (opengp150_core::STARTUP_VIEW_SIMPLIFIED, "Simplified"),
            (opengp150_core::STARTUP_VIEW_RIG_VIEW, "Original"),
            (opengp150_core::STARTUP_VIEW_CUSTOM, "Custom"),
        ]
    );
    let ui_src = include_str!("../src/ui.rs");
    assert!(
        !ui_src.contains("\"Rig View\""),
        "Desktop Suite must rename 'Rig View' to 'Original' everywhere"
    );
}

#[test]
fn device_popover_zero_nested_combobox_and_midi_mapper_easy_default() {
    let ui_src = include_str!("../src/ui.rs");
    let pop_start = ui_src
        .find("fn render_device_popover(")
        .expect("render_device_popover must exist");
    let pop_end = ui_src[pop_start..]
        .find("fn render_left_sidebar(")
        .map(|o| pop_start + o)
        .unwrap_or(ui_src.len());
    let pop_body = &ui_src[pop_start..pop_end];
    assert!(
        pop_body.contains("egui::Area::new"),
        "Device popover must use explicit anchored egui::Area"
    );
    assert!(
        !pop_body.contains("egui::ComboBox::from_id_salt("),
        "Device popover must NOT nest ComboBoxes inside popover"
    );
    assert!(
        ui_src.contains("midi_map_advanced: false"),
        "MIDI Mapper must default to Easy Setup"
    );
    assert!(
        ui_src.contains("\"Easy Setup\"") && ui_src.contains("\"Advanced\""),
        "MIDI Mapper must expose Easy Setup | Advanced segmented switch"
    );
}

#[test]
fn dual_amp_spacing_and_global_eq_rotary_knobs_regression() {
    let ui_src = include_str!("../src/ui.rs");
    assert!(
        ui_src.contains("let canvas_h = if is_dual { 228.0 } else { 118.0 };"),
        "Dual-amp signal path canvas must allocate generous vertical height"
    );
    let eq_start = ui_src
        .find("fn render_global_eq_tab(")
        .expect("render_global_eq_tab must exist");
    let eq_end = ui_src[eq_start..]
        .find("fn render_tuner_drum_tab(")
        .map(|o| eq_start + o)
        .unwrap_or(ui_src.len());
    let eq_body = &ui_src[eq_start..eq_end];
    assert!(
        eq_body.matches("rotary_knob(").count() >= 3,
        "Global EQ Band 1-4 cards must use aligned matte rotary_knob controls"
    );
}

#[test]
fn part2_inter_fonts_fs_ab_hold_custom_btn_map_and_zero_tofu_glyphs() {
    let ui_src = include_str!("../src/ui.rs");
    for forbidden in ['\u{25CF}', '\u{25BE}', '\u{25B4}', '\u{2192}'] {
        assert!(
            !ui_src.contains(forbidden),
            "src/ui.rs must not contain tofu/missing glyph U+{:04X}",
            forbidden as u32
        );
    }
    assert!(
        ui_src.contains("Inter-Regular.ttf")
            && ui_src.contains("Inter-Medium.ttf")
            && ui_src.contains("Inter-SemiBold.ttf"),
        "Desktop Suite must bundle OFL Inter Regular/Medium/SemiBold"
    );
    assert!(
        ui_src.contains("fs_ab_hold_mode")
            && ui_src.contains("\"Direct Looper\"")
            && ui_src.contains("\"Cycle Modes\""),
        "Global Settings must expose FS A+B Hold: Direct Looper | Cycle Modes"
    );
    assert!(
        ui_src.contains("lcdm_btn_map")
            && ui_src.contains("\"PARA Press\"")
            && ui_src.contains("CustomBtnAction::from_u8"),
        "Custom LCD GUI Maker must expose EDIT / PARA Press / BACK / GLOBAL button mapping"
    );
}
