// SPDX-License-Identifier: GPL-3.0-only
// Regression tests for OpenGP150 Hardware LCD & 1:1 Emulator QoL audit (#198).

use opengp150::emulator::{
    render_emulator_screen_for_test, verify_emulator_fssd_home_navigation,
    verify_emulator_qol_navigation,
};
use opengp150_core::lcd_ui::{LCD_HEIGHT, LCD_WIDTH, LcdNavState, UiPage};

#[test]
fn all_emulator_lcd_screens_render_distinct_non_empty_frames() {
    std::thread::Builder::new()
        .stack_size(16 * 1024 * 1024)
        .spawn(|| {
            all_emulator_lcd_screens_render_distinct_non_empty_frames_inner();
        })
        .expect("spawn test thread")
        .join()
        .expect("test thread panicked");
}

fn all_emulator_lcd_screens_render_distinct_non_empty_frames_inner() {
    let expected_pixels = (LCD_WIDTH as usize) * (LCD_HEIGHT as usize);
    let keys = [
        "simplified",
        "rig_view",
        "fx_grid",
        "fx_edit_knobs",
        "fx_edit_knobs_p2",
        "params",
        "chain",
        "stomp",
        "tuner_fs",
        "tuner_fs_p2",
        "toast",
        "custom_lcd",
        "custom_fx_edit",
        "custom_stomp",
        "global_grid",
        "global_audio",
        "global_calib",
        "global_midi_exp",
        "global_engine",
        "global_looper",
        "global_system",
        "global_eq",
        "exp",
        "save",
        "help",
        "setlist",
        "rhythm",
        "looper",
        "quickknobs",
        "autotrim",
    ];

    let mut rendered: Vec<(&str, Vec<u16>)> = Vec::with_capacity(keys.len());
    for key in keys {
        let fb = render_emulator_screen_for_test(key);
        assert_eq!(fb.len(), expected_pixels, "screen {key} must be 320x240");
        let non_black = fb.iter().filter(|&&p| p != 0).count();
        assert!(
            non_black > 2000,
            "screen {key} rendered nearly blank ({non_black} non-black px)"
        );
        rendered.push((key, fb));
    }

    let get = |k: &str| -> &[u16] {
        rendered
            .iter()
            .find(|(name, _)| *name == k)
            .map(|(_, fb)| fb.as_slice())
            .expect("rendered screen missing")
    };

    assert_ne!(get("simplified"), get("fx_grid"), "Simplified Home must differ from Classic FX Grid");
    assert_ne!(get("fx_edit_knobs"), get("fx_edit_knobs_p2"), "FX Edit Page 1 and Page 2 must differ");
    assert_ne!(get("fx_edit_knobs"), get("params"), "Simplified rotary FX Edit must differ from Classic params");
    assert_ne!(get("tuner_fs"), get("tuner_fs_p2"), "Precision Tuner Page 1 and Page 2 must differ");
    assert_ne!(get("toast"), get("stomp"), "Mode toast overlay must visibly render over Stomp Deck");
    assert_ne!(get("custom_fx_edit"), get("params"), "Custom FX Edit must not fall back to Classic BlockParams");
    assert_ne!(get("custom_stomp"), get("stomp"), "Custom Stomp Deck must not fall back to Classic StompGig");
    assert_ne!(get("global_grid"), get("global_audio"), "Global 2x3 grid must differ from Audio subpage");
}

#[test]
fn rotary_knob_redesign_aa_dial_contrast_focus_and_no_route_box() {
    std::thread::Builder::new()
        .stack_size(16 * 1024 * 1024)
        .spawn(|| {
            let k1 = render_emulator_screen_for_test("fx_edit_k1");
            let k2 = render_emulator_screen_for_test("fx_edit_k2");
            let mid = render_emulator_screen_for_test("fx_edit_mid");
            let max = render_emulator_screen_for_test("fx_edit_max");
            let simp = render_emulator_screen_for_test("simplified");
            let fssd = render_emulator_screen_for_test("stomp");
            let custom = render_emulator_screen_for_test("custom_lcd");

            assert_ne!(k1, k2, "active focus switch K1 -> K2 must visibly change contrast");
            assert_ne!(k1, mid, "Page 1 and Page 2 mid rotary screens must differ");
            assert_ne!(k1, max, "Max rotary arc fill must visibly differ from default");
            assert!(simp.iter().filter(|&&p| p != 0).count() > 2000);
            assert!(fssd.iter().filter(|&&p| p != 0).count() > 2000);
            assert!(custom.iter().filter(|&&p| p != 0).count() > 2000);

            // Confirm smooth anti-aliased RGB565 dial produces many distinct blended colors in K1 dial box.
            let mut distinct = std::collections::BTreeSet::new();
            for y in 95usize..149 {
                for x in 30usize..86 {
                    distinct.insert(k1[y * (LCD_WIDTH as usize) + x]);
                }
            }
            assert!(
                distinct.len() >= 10,
                "SDF anti-aliased rotary dial should emit >=10 blended RGB565 shades (got {})",
                distinct.len()
            );

            // Confirm bordered `ROUTE: L+R` box at y=66 (x=10..108) was removed in favor of plain text.
            let bg = k1[66 * (LCD_WIDTH as usize) + 12];
            let border_pixels = (10usize..108)
                .filter(|&x| k1[66 * (LCD_WIDTH as usize) + x] != bg)
                .count();
            assert_eq!(
                border_pixels, 0,
                "non-interactive Route label must not have a top border line at y=66"
            );
        })
        .expect("spawn test thread")
        .join()
        .expect("test thread panicked");
}

#[test]
fn emulator_qol_encoders_knobs_and_navigation_no_dead_ends() {
    std::thread::Builder::new()
        .stack_size(16 * 1024 * 1024)
        .spawn(|| {
            verify_emulator_fssd_home_navigation();
            verify_emulator_qol_navigation();
        })
        .expect("spawn test thread")
        .join()
        .expect("test thread panicked");
}

#[test]
fn lcd_nav_return_stack_single_pop_preserves_intermediate_home() {
    // Regression for main.rs SW_BACK double-pop bug: StompGig -> Home -> BlockParams -> BACK -> Home -> BACK -> StompGig
    let mut nav = LcdNavState::new_for_boot(opengp150_core::STARTUP_VIEW_SIMPLIFIED, 1);
    assert_eq!(nav.main_view, UiPage::StompGig);

    let p1 = nav.enter_home_from(UiPage::StompGig);
    assert_eq!(p1, UiPage::Home);
    nav.record_enter_overlay(UiPage::Home);

    let ret1 = nav.pop_return_screen();
    assert_eq!(ret1, UiPage::Home, "First BACK from BlockParams must return to Home, not skip to StompGig");
    let ret2 = nav.back_from_home(1);
    assert_eq!(ret2, Some(UiPage::StompGig), "Second BACK from Home must return to StompGig");
}

#[test]
fn wave1_v062_fs_ab_hold_custom_btn_map_and_aa_fonts() {
    std::thread::Builder::new()
        .stack_size(16 * 1024 * 1024)
        .spawn(|| {
            opengp150::emulator::verify_emulator_wave1_v062();

            // Verify smooth 4-bit AA proportional Inter text renders blended RGB565 shades on Simplified Home.
            let fb = render_emulator_screen_for_test("simplified");
            let mut shades = std::collections::BTreeSet::new();
            // Header text region `P001 OpenGP150`
            for y in 6usize..22 {
                for x in 36usize..112 {
                    shades.insert(fb[y * (LCD_WIDTH as usize) + x]);
                }
            }
            assert!(
                shades.len() >= 6,
                "4-bit AA proportional LCD font must emit >=6 blended RGB565 shades (got {})",
                shades.len()
            );
        })
        .expect("spawn test thread")
        .join()
        .expect("test thread panicked");
}
