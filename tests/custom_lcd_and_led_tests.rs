// SPDX-License-Identifier: GPL-3.0-only
// Focused regression tests for Multi-Screen OGL2 CustomLcdLayout, FS_LED_WHITE = 7,
// and Default Simplified Startup View:
// - Legacy OGL1 (223 B) -> OGL2 (252 B) backward-compatible decode
// - 3-screen OGL2 round-trip (Home=0, FX Edit=1, Stomp Deck=2) + CRC16 validation
// - Per-widget props: page (0=All, 1..=7=Page 0..6), z_order, hidden/visible, font_scale, align, radius, fill, border
// - All 7 neutral trademark-free starter templates
// - FS_LED_WHITE = 7 across GlobalSettings, StompAssign, and OgpSharePayload
// - CMD_CUSTOM_LCD_LAYOUT (0x330E0) multi-screen read/write/template + flags&0x02 activating Custom view
// - GlobalSettings::defaults().startup_view == STARTUP_VIEW_SIMPLIFIED (1)

use opengp150_core::fw_node::{FwNode, FwSysExReceiver};
use opengp150_core::midi::StompAssign;
use opengp150_core::ogp_bundle::OgpSharePayload;
use opengp150_core::{
    CMD_CUSTOM_LCD_LAYOUT, CUSTOM_LCD_FLAG_ACTIVATE_VIEW, CUSTOM_LCD_FLAG_ENABLED,
    CUSTOM_LCD_MAGIC, CUSTOM_LCD_MAGIC_V1, CUSTOM_LCD_MAX_WIDGETS, CUSTOM_LCD_SCREEN_COUNT,
    CUSTOM_LCD_SCREEN_FX_EDIT, CUSTOM_LCD_SCREEN_HOME, CUSTOM_LCD_SCREEN_STOMP,
    CUSTOM_LCD_TEMPLATE_COUNT, CUSTOM_LCD_TEMPLATE_NAMES, CUSTOM_LCD_V1_WIRE_LEN,
    CUSTOM_LCD_V2_WIRE_LEN, CUSTOM_LCD_WIRE_LEN, CustomLcdLayout, FS_LED_MAX, FS_LED_WHITE,
    GlobalSettings, LcdWidget, LcdWidgetKind, PresetControlMap, PresetScenes, STARTUP_VIEW_CUSTOM,
    STARTUP_VIEW_RIG_VIEW, STARTUP_VIEW_SIMPLIFIED,
};

fn build_request_sysex(sub: u8, cmd: u32, body: &[u8], tag: u8) -> Vec<u8> {
    let declared_len = (4 + body.len()) as u16;
    let mut msg = Vec::with_capacity(8 + body.len());
    msg.push(0x01);
    msg.push(0x00);
    msg.extend_from_slice(&declared_len.to_le_bytes());
    msg.push(sub);
    msg.push(((cmd >> 16) & 0xFF) as u8);
    msg.push((cmd & 0xFF) as u8);
    msg.push(((cmd >> 8) & 0xFF) as u8);
    msg.extend_from_slice(body);
    msg[1] = opengp150_core::crc8(&msg[4..]);

    const FRAME_CHUNK: usize = 0x78;
    let msg_len = msg.len();
    let total_chunks = msg_len.div_ceil(FRAME_CHUNK).max(1);
    let mut out = Vec::new();
    for seq in 0..total_chunks {
        let offset = seq * FRAME_CHUNK;
        let end = (offset + FRAME_CHUNK).min(msg_len);
        let slice = &msg[offset..end];
        let syx_len = 10 + slice.len() * 2;
        let mut syx = vec![0u8; syx_len];
        syx[0] = 0xF0;
        syx[1] = 0x7F;
        syx[3] = (msg_len & 0x7F) as u8;
        syx[4] = (msg_len >> 7) as u8;
        syx[5] = (offset & 0x7F) as u8;
        syx[6] = (offset >> 7) as u8;
        syx[7] = tag;
        syx[8] = seq as u8;
        for (i, &b) in slice.iter().enumerate() {
            syx[9 + i * 2] = b >> 4;
            syx[10 + i * 2] = b & 0x0F;
        }
        syx[2] = opengp150_core::crc8(&syx[3..syx_len - 1]) & 0x7F;
        syx[syx_len - 1] = 0xF7;
        out.extend_from_slice(&syx);
    }
    out
}

fn feed_sysex_stream(rx: &mut FwSysExReceiver, node: &mut FwNode, stream: &[u8]) -> Vec<(u32, Vec<u8>)> {
    let mut reply_frames = Vec::new();
    let mut start = None;
    for (i, &b) in stream.iter().enumerate() {
        if b == 0xF0 {
            start = Some(i);
        } else if b == 0xF7 {
            if let Some(s) = start.take() {
                let _ = rx.process_sysex(node, &stream[s..=i], |f| reply_frames.push(f.to_vec()));
            }
        }
    }
    let mut out = Vec::new();
    let mut acc = Vec::new();
    let mut expected = 0usize;
    for syx in &reply_frames {
        if syx.len() < 10 || syx[0] != 0xF0 || syx[1] != 0x7F {
            continue;
        }
        let total = (syx[3] as usize) | ((syx[4] as usize) << 7);
        let offset = (syx[5] as usize) | ((syx[6] as usize) << 7);
        if offset == 0 {
            acc.clear();
            expected = total;
        }
        for pair in syx[9..syx.len() - 1].chunks_exact(2) {
            acc.push((pair[0] << 4) | (pair[1] & 0x0F));
        }
        if acc.len() >= expected && expected >= 8 {
            let cmd = ((acc[5] as u32) << 16) | ((acc[7] as u32) << 8) | (acc[6] as u32);
            out.push((cmd, acc[8..expected].to_vec()));
            acc.clear();
            expected = 0;
        }
    }
    out
}

#[test]
fn ogl2_multi_screen_roundtrip_widget_props_and_v1_compat() {
    assert_eq!(CUSTOM_LCD_WIRE_LEN, 256);
    assert_eq!(CUSTOM_LCD_V2_WIRE_LEN, 252);
    assert_eq!(CUSTOM_LCD_V1_WIRE_LEN, 223);
    assert_eq!(CUSTOM_LCD_SCREEN_COUNT, 3);
    assert_eq!(LcdWidgetKind::COUNT, 18);

    // 1. All 7 neutral templates encode/decode cleanly and stay within 320x240.
    assert_eq!(CUSTOM_LCD_TEMPLATE_COUNT, 7);
    assert_eq!(
        CUSTOM_LCD_TEMPLATE_NAMES,
        [
            "Compact 3-Knob",
            "Block Matrix",
            "FX Chain Grid",
            "Classic Rig",
            "Stage Deck",
            "Big Stage",
            "Blank Canvas",
        ]
    );
    for t in 0..CUSTOM_LCD_TEMPLATE_COUNT as u8 {
        for sid in 0..CUSTOM_LCD_SCREEN_COUNT as u8 {
            let tpl = CustomLcdLayout::factory_template_for_screen(t, sid);
            assert_eq!(tpl.screen_id, sid);
            if t == 6 {
                assert_eq!(tpl.widget_count, 0, "Blank Canvas must start empty");
            } else {
                assert!(
                    tpl.widget_count > 0 && (tpl.widget_count as usize) <= CUSTOM_LCD_MAX_WIDGETS
                );
            }
            for w in &tpl.widgets[..tpl.widget_count as usize] {
                assert!(w.x + w.w <= 320 && w.y + w.h <= 240, "widget exceeds 320x240");
            }
            let mut wire = [0u8; CUSTOM_LCD_WIRE_LEN];
            tpl.encode(&mut wire);
            assert_eq!(&wire[0..4], &CUSTOM_LCD_MAGIC);
            let dec = CustomLcdLayout::decode(&wire).expect("decode OGL2 template");
            assert_eq!(dec, tpl);

            // Bit flip must reject CRC16
            let mut bad = wire;
            bad[40] ^= 0x01;
            assert!(CustomLcdLayout::decode(&bad).is_none());
        }
    }

    // 2. Per-widget extended props: page (0=All, 1..=7), z_order, hidden, font_scale, align, radius, fill, border.
    let mut custom = CustomLcdLayout::factory_template_for_screen(6, CUSTOM_LCD_SCREEN_FX_EDIT);
    custom.flags = CUSTOM_LCD_FLAG_ENABLED | CUSTOM_LCD_FLAG_ACTIVATE_VIEW;
    let mut w0 = LcdWidget::new(LcdWidgetKind::RotaryKnob, 12, 34, 72, 96, 25, 0);
    w0.set_color_idx(11);
    w0.set_font_scale(2);
    w0.set_fill(true);
    w0.set_border(true);
    w0.set_align(1);
    w0.set_radius(3);
    w0.set_visible(true);
    w0.set_page(2); // Page 1 (0-based)
    w0.z_order = 42;

    let mut w1 = LcdWidget::new(LcdWidgetKind::LooperMini, 100, 140, 120, 32, 0, 0);
    w1.set_visible(false);
    w1.set_page(0); // All pages (but hidden)
    w1.z_order = 5;

    let mut w2 = LcdWidget::new(LcdWidgetKind::ShapePrim, 4, 180, 312, 2, 1, 0x85);
    w2.set_page(7); // Max page = 7 (Page 6 0-based)
    w2.z_order = 200;

    custom.widgets[0] = w0;
    custom.widgets[1] = w1;
    custom.widgets[2] = w2;
    custom.widget_count = 3;

    let mut wire = [0u8; CUSTOM_LCD_WIRE_LEN];
    custom.encode(&mut wire);
    let dec = CustomLcdLayout::decode(&wire).expect("decode custom OGL2");
    assert_eq!(dec, custom);
    assert!(dec.screen_enabled());
    assert!(dec.activate_custom_view());

    let rw0 = dec.widgets[0];
    assert_eq!(rw0.color_idx(), 11);
    assert_eq!(rw0.font_scale(), 2);
    assert!(rw0.has_fill() && rw0.has_border());
    assert_eq!(rw0.align(), 1);
    assert_eq!(rw0.radius(), 3);
    assert!(rw0.is_visible());
    assert_eq!(rw0.page(), 2);
    assert_eq!(rw0.z_order, 42);
    assert!(!rw0.visible_on_page(0));
    assert!(rw0.visible_on_page(1));

    let rw1 = dec.widgets[1];
    assert!(!rw1.is_visible());
    assert!(!rw1.visible_on_page(0));
    assert_eq!(rw1.z_order, 5);

    let rw2 = dec.widgets[2];
    assert_eq!(rw2.page(), 7);
    assert!(rw2.visible_on_page(6));
    assert!(!rw2.visible_on_page(5));

    // 3. Legacy v1 OGL1 (223 B) backward-compatible decode -> Screen 0 enabled.
    let v1_src = CustomLcdLayout::factory_template(3); // Classic Rig (only v1 kinds 0..=14)
    let mut v1_wire = [0u8; CUSTOM_LCD_V1_WIRE_LEN];
    v1_src.encode_v1(&mut v1_wire);
    assert_eq!(&v1_wire[0..4], &CUSTOM_LCD_MAGIC_V1);
    let v1_dec = CustomLcdLayout::decode(&v1_wire).expect("decode legacy OGL1");
    assert_eq!(v1_dec.screen_id, CUSTOM_LCD_SCREEN_HOME);
    assert!(v1_dec.screen_enabled());
    assert_eq!(v1_dec.widget_count, v1_src.widget_count);
    assert_eq!(v1_dec.knob_targets, v1_src.knob_targets);
}

#[test]
fn fw_node_multi_screen_custom_lcd_protocol_and_activate_flag() {
    let mut node = Box::new(FwNode::new());
    node.init_defaults();
    let mut rx = FwSysExReceiver::new();

    // Default startup_view is Simplified (1) for new users; legacy <81 B decode keeps Rig View (0).
    assert_eq!(node.global.startup_view, STARTUP_VIEW_SIMPLIFIED);
    let mut gwire = [0u8; GlobalSettings::WIRE_LEN];
    node.global.encode(&mut gwire);
    assert_eq!(GlobalSettings::decode(&gwire[..80]).unwrap().startup_view, STARTUP_VIEW_RIG_VIEW);

    // Write distinct OGL2 layouts to Screen 1 (FX Edit) and Screen 2 (Stomp Deck) with activate flag.
    let mut s1 = CustomLcdLayout::factory_template_for_screen(1, CUSTOM_LCD_SCREEN_FX_EDIT);
    s1.flags = CUSTOM_LCD_FLAG_ENABLED;
    let mut body1 = vec![1u8];
    let mut w1 = [0u8; CUSTOM_LCD_WIRE_LEN];
    s1.encode(&mut w1);
    body1.extend_from_slice(&w1);
    let syx1 = build_request_sysex(0, CMD_CUSTOM_LCD_LAYOUT, &body1, 1);
    let pkts1 = feed_sysex_stream(&mut rx, &mut node, &syx1);
    let (_, rep1) = pkts1.iter().find(|(c, _)| *c == CMD_CUSTOM_LCD_LAYOUT).unwrap();
    assert_eq!(CustomLcdLayout::decode(rep1), Some(s1));
    assert_eq!(*node.custom_lcd_screen(CUSTOM_LCD_SCREEN_FX_EDIT), s1);
    assert!(node.pending_lcd_layout_save);
    assert!(!node.pending_lcd_view_activate);
    assert_eq!(node.global.startup_view, STARTUP_VIEW_SIMPLIFIED);

    // Screen 2 write with CUSTOM_LCD_FLAG_ACTIVATE_VIEW must flip startup_view = Custom & arm view activate.
    let mut s2 = CustomLcdLayout::factory_template_for_screen(4, CUSTOM_LCD_SCREEN_STOMP);
    s2.flags = CUSTOM_LCD_FLAG_ENABLED | CUSTOM_LCD_FLAG_ACTIVATE_VIEW;
    let mut body2 = vec![1u8];
    let mut w2 = [0u8; CUSTOM_LCD_WIRE_LEN];
    s2.encode(&mut w2);
    body2.extend_from_slice(&w2);
    let syx2 = build_request_sysex(0, CMD_CUSTOM_LCD_LAYOUT, &body2, 2);
    let pkts2 = feed_sysex_stream(&mut rx, &mut node, &syx2);
    let (_, rep2) = pkts2.iter().find(|(c, _)| *c == CMD_CUSTOM_LCD_LAYOUT).unwrap();
    assert_eq!(CustomLcdLayout::decode(rep2), Some(s2));
    assert_eq!(*node.custom_lcd_screen(CUSTOM_LCD_SCREEN_STOMP), s2);
    assert_eq!(node.global.startup_view, STARTUP_VIEW_CUSTOM);
    assert!(node.pending_lcd_view_activate);

    // Polled read op=0 [0, screen_id] returns each screen independently.
    for (sid, expected) in [
        (CUSTOM_LCD_SCREEN_FX_EDIT, s1),
        (CUSTOM_LCD_SCREEN_STOMP, s2),
    ] {
        let req = build_request_sysex(0, CMD_CUSTOM_LCD_LAYOUT, &[0, sid], 3 + sid);
        let pkts = feed_sysex_stream(&mut rx, &mut node, &req);
        let (_, rep) = pkts.iter().find(|(c, _)| *c == CMD_CUSTOM_LCD_LAYOUT).unwrap();
        assert_eq!(CustomLcdLayout::decode(rep), Some(expected));
    }

    // Template reset op=2 [2, tpl=5 (Big Stage), screen=0] applies to Screen 0 without touching Screen 1/2.
    let req_tpl = build_request_sysex(0, CMD_CUSTOM_LCD_LAYOUT, &[2, 5, CUSTOM_LCD_SCREEN_HOME], 7);
    let pkts_tpl = feed_sysex_stream(&mut rx, &mut node, &req_tpl);
    let (_, rep_tpl) = pkts_tpl.iter().find(|(c, _)| *c == CMD_CUSTOM_LCD_LAYOUT).unwrap();
    let expected_s0 = CustomLcdLayout::factory_template_for_screen(5, CUSTOM_LCD_SCREEN_HOME);
    assert_eq!(CustomLcdLayout::decode(rep_tpl), Some(expected_s0));
    assert_eq!(node.custom_lcd, expected_s0);
    assert_eq!(*node.custom_lcd_screen(CUSTOM_LCD_SCREEN_FX_EDIT), s1);
    assert_eq!(*node.custom_lcd_screen(CUSTOM_LCD_SCREEN_STOMP), s2);
}

#[test]
fn fs_led_white_7_roundtrip_globals_stomp_and_ogp_bundle() {
    assert_eq!(FS_LED_WHITE, 7);
    assert_eq!(FS_LED_MAX, 7);

    // 1. GlobalSettings scene_led_colors preserves 7 (White) and clamps >7 to 7.
    let mut g = GlobalSettings::defaults();
    g.scene_led_colors = [FS_LED_WHITE, 4, 5, 9];
    let mut wire = [0u8; GlobalSettings::WIRE_LEN];
    g.encode(&mut wire);
    let g_dec = GlobalSettings::decode(&wire).expect("decode globals with White LED");
    assert_eq!(g_dec.scene_led_colors, [7, 4, 5, 7]);

    // 2. StompAssign.led_color preserves 7 (White) and clamps >7 to 7.
    let mut st = StompAssign::zeroed();
    st.led_color = FS_LED_WHITE;
    let mut sw = [0u8; StompAssign::WIRE_LEN];
    st.encode(&mut sw);
    assert_eq!(StompAssign::decode(&sw).unwrap().led_color, FS_LED_WHITE);
    sw[5] = 12;
    assert_eq!(StompAssign::decode(&sw).unwrap().led_color, FS_LED_MAX);

    // 3. OgpSharePayload preserves 7 (White) in scene_led_colors.
    let mut node = Box::new(FwNode::new());
    node.init_defaults();
    let payload = OgpSharePayload {
        version: 1,
        preset: node.active_preset,
        ctrl_map: PresetControlMap::default(),
        midi_cfg: node.midi_cfg,
        scenes: PresetScenes::default(),
        scene_led_colors: [7, 6, 5, 4],
    };
    let code = payload.encode_share_code();
    let parsed = OgpSharePayload::decode_share_code(&code).expect("decode OGP share code");
    assert_eq!(parsed.scene_led_colors, [7, 6, 5, 4]);
}
