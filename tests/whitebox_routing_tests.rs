// SPDX-License-Identifier: GPL-3.0-only
// Regression tests for OpenGP150 Whitebox Analog Circuit Modeler Upgrade:
// (a) All 8 built-in schematic amps: distinct 1:1 topologies, finite non-clipping gain-matched RMS,
//     and distinct pre/inter-stage/post-gain B/M/T + Gain harmonic responses.
// (b) Reorderable WhiteboxRouting: Pre-EQ -> Preamp Gain vs Preamp Gain -> Post-EQ measurable
//     spectral/harmonic difference on a 110 + 220 + 440 Hz chord.
// (c) 80-byte OWBX wire round-trip for all 24 permutations + MidStack (24) + active_schematic_id (0..=7)
//     and backward-compatible legacy byte[7]==0 decode.
// (d) FwNode CMD_CUSTOM_WHITEBOX enabled=false keeps Slot 4 active and selects active_schematic_id.

use opengp150_core::fw_node::{FwNode, FwSysExReceiver};
use opengp150_core::whitebox::{
    BUILTIN_AMP_COUNT, BUILTIN_AMP_METAS, BuiltinAmpId, OWBX_WIRE_LEN, ROUTING_CODE_CLASSIC,
    ROUTING_CODE_MID_STACK, ROUTING_CODE_POST_PREAMP_EQ, ROUTING_CODE_PRE_STACK, ROUTING_PERMS_4,
    WB_STAGE_POWER, WB_STAGE_PRE, WB_STAGE_PREAMP, WB_STAGE_TONESTACK, WhiteboxEngine,
    WhiteboxRoutingPreset, WhiteboxSpec, whitebox_order_from_code, whitebox_perm_index,
    whitebox_schematic_from_token, whitebox_schematic_token, whitebox_stage_from_token,
    whitebox_stage_token,
};
use opengp150_core::{
    CMD_CUSTOM_WHITEBOX, default_params_for_effect, effect_id_for_model, effect_model_from_id,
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

    let msg_len = msg.len();
    let mut syx = Vec::with_capacity(10 + msg_len * 2);
    syx.push(0xF0);
    syx.push(0x7F);
    syx.push(0x00);
    syx.push((msg_len & 0x7F) as u8);
    syx.push((msg_len >> 7) as u8);
    syx.push(0x00);
    syx.push(0x00);
    syx.push(tag);
    syx.push(0x00);
    for &b in &msg {
        syx.push(b >> 4);
        syx.push(b & 0x0F);
    }
    let crc = opengp150_core::crc8(&syx[3..]) & 0x7F;
    syx[2] = crc;
    syx.push(0xF7);
    syx
}

fn chord_sample(sample_idx: usize) -> f32 {
    let t = sample_idx as f32 / 48_000.0;
    0.16 * (std::f32::consts::TAU * 110.0 * t).sin()
        + 0.12 * (std::f32::consts::TAU * 220.0 * t).sin()
        + 0.08 * (std::f32::consts::TAU * 440.0 * t).sin()
}

fn render_custom_chord(spec: WhiteboxSpec, blocks: usize) -> Vec<f32> {
    let mut eng = Box::new(WhiteboxEngine::zeroed());
    eng.set_sample_rate(48_000);
    eng.load_spec(spec);
    let params = [50.0f32; 16];
    let mut out = Vec::with_capacity(blocks * 64);
    for blk in 0..blocks {
        let mut l = [0.0f32; 64];
        let mut r = [0.0f32; 64];
        for i in 0..64 {
            let s = chord_sample(blk * 64 + i);
            l[i] = s;
            r[i] = s;
        }
        eng.process_stereo_routed(&mut l, &mut r, &params, 0);
        out.extend_from_slice(&l);
    }
    out
}

fn rms(xs: &[f32]) -> f32 {
    let sq: f64 = xs.iter().map(|&v| (v as f64) * (v as f64)).sum();
    (sq / xs.len().max(1) as f64).sqrt() as f32
}

fn dft_mag(xs: &[f32], freq_hz: f32) -> f32 {
    let mut re = 0.0f64;
    let mut im = 0.0f64;
    for (i, &x) in xs.iter().enumerate() {
        let ph = std::f64::consts::TAU * (freq_hz as f64) * (i as f64) / 48_000.0;
        re += (x as f64) * ph.cos();
        im -= (x as f64) * ph.sin();
    }
    ((re * re + im * im).sqrt() / xs.len().max(1) as f64) as f32
}

#[test]
fn whitebox_all_8_builtin_amps_topologies_gain_match_and_eq_interaction() {
    assert_eq!(BUILTIN_AMP_COUNT, 16);
    assert_eq!(BUILTIN_AMP_METAS.len(), 16);

    // 1. Verify all 8 schematic amps have unique short names, distinct topologies, and finite gain-matched RMS.
    let mut short_names = Vec::new();
    let mut rms_values = Vec::new();
    for amp_idx in 0..BUILTIN_AMP_COUNT {
        let meta = &BUILTIN_AMP_METAS[amp_idx];
        assert!(
            !short_names.contains(&meta.short_name),
            "duplicate built-in amp short_name: {}",
            meta.short_name
        );
        short_names.push(meta.short_name);
        assert!(meta.stages.len() >= 5, "{} missing stages", meta.short_name);

        let mut eng = Box::new(WhiteboxEngine::zeroed());
        eng.set_sample_rate(48_000);
        let eid = effect_id_for_model(4, amp_idx);
        let mut params = default_params_for_effect(eid, 4);
        params[0] = 50.0; // Gain
        params[1] = 50.0; // Master
        params[2] = 50.0; // Bass
        params[3] = 50.0; // Mid
        params[4] = 50.0; // Treble
        params[5] = 50.0; // Presence

        let mut steady = Vec::new();
        let mut peak = 0.0f32;
        for blk in 0..32usize {
            let mut l = [0.0f32; 64];
            let mut r = [0.0f32; 64];
            for i in 0..64 {
                let s = chord_sample(blk * 64 + i);
                l[i] = s;
                r[i] = s;
            }
            eng.process_builtin_stereo_bank(0, amp_idx, &mut l, &mut r, &params, 0);
            for &v in &l {
                assert!(v.is_finite(), "{} produced non-finite sample", meta.short_name);
                peak = peak.max(v.abs());
            }
            if blk >= 16 {
                steady.extend_from_slice(&l);
            }
        }
        let amp_rms = rms(&steady);
        assert!(
            amp_rms > 0.03 && amp_rms < 0.45 && peak < 1.25,
            "{} out of gain-matched non-clipping bounds: rms={amp_rms:.4} peak={peak:.4}",
            meta.short_name
        );
        rms_values.push(amp_rms);
    }

    // Check gain-matching spread across all 8 built-in amps stays within a tight musical range.
    let min_rms = rms_values.iter().copied().fold(f32::INFINITY, f32::min);
    let max_rms = rms_values.iter().copied().fold(0.0f32, f32::max);
    let spread_db = 20.0 * (max_rms / min_rms.max(1e-6)).log10();
    assert!(
        spread_db < 9.0,
        "built-in amp RMS spread too wide ({spread_db:.2} dB): {rms_values:?}"
    );

    // 2. Verify distinct pre-gain (DBLCAL), inter-stage Baxandall + FAC (CT120), and post-CF (STK800)
    //    B/M/T + Gain response.
    let measure_eq_spectrum = |amp_idx: usize, gain_val: f32, bass_val: f32, treb_val: f32, p6_override: Option<f32>| -> (f32, f32, f32) {
        let mut eng = Box::new(WhiteboxEngine::zeroed());
        eng.set_sample_rate(48_000);
        let eid = effect_id_for_model(4, amp_idx);
        let mut params = default_params_for_effect(eid, 4);
        params[0] = gain_val;
        params[1] = 50.0;
        params[2] = bass_val;
        params[3] = 50.0;
        params[4] = treb_val;
        if let Some(v6) = p6_override {
            params[6] = v6;
        }
        let mut steady = Vec::new();
        for blk in 0..32usize {
            let mut l = [0.0f32; 64];
            let mut r = [0.0f32; 64];
            for i in 0..64 {
                let t = (blk * 64 + i) as f32 / 48_000.0;
                // Wideband guitar probe spanning Bass (110 Hz), Mid (550 Hz), and Treble (2400 Hz).
                let s = 0.14 * (std::f32::consts::TAU * 110.0 * t).sin()
                    + 0.10 * (std::f32::consts::TAU * 550.0 * t).sin()
                    + 0.09 * (std::f32::consts::TAU * 2400.0 * t).sin();
                l[i] = s;
                r[i] = s;
            }
            eng.process_builtin_stereo_bank(0, amp_idx, &mut l, &mut r, &params, 0);
            if blk >= 16 {
                steady.extend_from_slice(&l);
            }
        }
        (dft_mag(&steady, 110.0), dft_mag(&steady, 2400.0), dft_mag(&steady, 330.0))
    };

    let (dbl_lo_cut, dbl_hi_cut, dbl_h3_cut) = measure_eq_spectrum(BuiltinAmpId::CaliDoubleClean as usize, 65.0, 10.0, 90.0, None);
    let (dbl_lo_bst, dbl_hi_bst, dbl_h3_bst) = measure_eq_spectrum(BuiltinAmpId::CaliDoubleClean as usize, 65.0, 90.0, 10.0, None);
    assert!(
        (dbl_lo_bst / dbl_hi_bst.max(1e-6)) > (dbl_lo_cut / dbl_hi_cut.max(1e-6)) * 1.4,
        "DBLCAL pre-gain TMB must shift low/high tilt"
    );
    assert!((dbl_h3_bst - dbl_h3_cut).abs() > 1e-4, "DBLCAL pre-gain EQ must alter harmonics");

    let (ct_lo_cut, ct_hi_cut, ct_h3_cut) = measure_eq_spectrum(BuiltinAmpId::CitrusRoar120 as usize, 40.0, 10.0, 90.0, Some(4.0));
    let (ct_lo_bst, ct_hi_bst, ct_h3_bst) = measure_eq_spectrum(BuiltinAmpId::CitrusRoar120 as usize, 40.0, 90.0, 10.0, Some(4.0));
    assert!(
        (ct_lo_bst / ct_hi_bst.max(1e-6)) > (ct_lo_cut / ct_hi_cut.max(1e-6)) * 1.3,
        "CT120 inter-stage Baxandall must shift low/high tilt"
    );
    assert!((ct_h3_bst - ct_h3_cut).abs() > 1e-4, "CT120 inter-stage Baxandall must alter post-EQ harmonics");
    // CT120 6-position FAC switch: Pos 0 (338.6 Hz HPF) vs Pos 5 (3.4 Hz full doom)
    let (ct_fac_tight, _, _) = measure_eq_spectrum(BuiltinAmpId::CitrusRoar120 as usize, 40.0, 60.0, 50.0, Some(0.0));
    let (ct_fac_doom, _, _) = measure_eq_spectrum(BuiltinAmpId::CitrusRoar120 as usize, 40.0, 60.0, 50.0, Some(5.0));
    assert!(
        ct_fac_doom > ct_fac_tight * 1.3,
        "CT120 FAC Pos 5 (3.4 Hz) must deliver heavier 110 Hz low end than Pos 0 (338.6 Hz): {ct_fac_doom:.4} vs {ct_fac_tight:.4}"
    );

    let (stk_lo_cut, stk_hi_cut, _) = measure_eq_spectrum(BuiltinAmpId::BritStack800 as usize, 65.0, 10.0, 90.0, None);
    let (stk_lo_bst, stk_hi_bst, _) = measure_eq_spectrum(BuiltinAmpId::BritStack800 as usize, 65.0, 90.0, 10.0, None);
    assert!(
        (stk_lo_bst / stk_hi_bst.max(1e-6)) > (stk_lo_cut / stk_hi_cut.max(1e-6)) * 1.4,
        "STK800 post-CF TMB must shift low/high tilt"
    );
}

#[test]
fn whitebox_routing_pre_eq_vs_post_eq_and_midstack_differ_measurably() {
    let mut base = WhiteboxSpec::preset(0);
    base.enabled = true;
    base.drive_db = 34.0;
    base.hardness = 1.9;
    base.bass = 15.0; // Heavy low cut + high boost so Pre-EQ vs Post-EQ clipping diverges strongly
    base.mid = 75.0;
    base.treble = 88.0;
    base.presence = 70.0;

    let mut spec_pre = base;
    spec_pre.set_routing_preset(WhiteboxRoutingPreset::PreStack); // [0, 2, 1, 3]: Pre -> ToneStack -> Preamp -> Power

    let mut spec_post = base;
    spec_post.set_routing_preset(WhiteboxRoutingPreset::Classic); // [0, 1, 2, 3]: Pre -> Preamp -> ToneStack -> Power

    let mut spec_mid = base;
    spec_mid.set_routing_preset(WhiteboxRoutingPreset::MidStack); // code 24: Pre -> V1A -> ToneStack -> V1B/V2 -> Power

    let y_pre = render_custom_chord(spec_pre, 32);
    let y_post = render_custom_chord(spec_post, 32);
    let y_mid = render_custom_chord(spec_mid, 32);

    let s_pre = &y_pre[16 * 64..];
    let s_post = &y_post[16 * 64..];
    let s_mid = &y_mid[16 * 64..];

    for xs in [s_pre, s_post, s_mid] {
        assert!(xs.iter().all(|v| v.is_finite()), "routing output must stay finite");
        assert!(rms(xs) > 0.02, "routing output must be audible");
    }

    let diff_pre_post = rms(
        &s_pre
            .iter()
            .zip(s_post.iter())
            .map(|(a, b)| a - b)
            .collect::<Vec<_>>(),
    );
    let diff_mid_post = rms(
        &s_mid
            .iter()
            .zip(s_post.iter())
            .map(|(a, b)| a - b)
            .collect::<Vec<_>>(),
    );
    let diff_mid_pre = rms(
        &s_mid
            .iter()
            .zip(s_pre.iter())
            .map(|(a, b)| a - b)
            .collect::<Vec<_>>(),
    );

    assert!(
        diff_pre_post > 0.015,
        "Pre-EQ -> Preamp Gain vs Preamp Gain -> Post-EQ must differ measurably on 110+220+440 Hz chord, got diff_rms={diff_pre_post:.5}"
    );
    assert!(
        diff_mid_post > 0.01 && diff_mid_pre > 0.01,
        "MidStack split routing (code 24) must differ measurably from both Classic and PreStack (mid_post={diff_mid_post:.5}, mid_pre={diff_mid_pre:.5})"
    );
}

#[test]
fn whitebox_owbx_80_byte_wire_roundtrip_all_25_codes_and_legacy_compat() {
    assert_eq!(OWBX_WIRE_LEN, 80);

    // 1. Verify all 24 permutations + MidStack (24) and all 8 schematic IDs round-trip losslessly in 80 B.
    for code in 0..=ROUTING_CODE_MID_STACK {
        let (order, split) = whitebox_order_from_code(code);
        if code < 24 {
            assert!(!split);
            assert_eq!(whitebox_perm_index(order), code);
            assert_eq!(ROUTING_PERMS_4[code as usize], order);
        } else {
            assert!(split);
            assert_eq!(order, [WB_STAGE_PRE, WB_STAGE_PREAMP, WB_STAGE_TONESTACK, WB_STAGE_POWER]);
        }

        for sch in 0..(BUILTIN_AMP_COUNT as u8) {
            let mut spec = WhiteboxSpec::from_builtin(BuiltinAmpId::from_usize(sch as usize));
            spec.enabled = (code & 1) != 0;
            spec.apply_routing_code(code);
            spec.active_schematic_id = sch;

            let mut wire = [0u8; OWBX_WIRE_LEN];
            spec.encode(&mut wire);
            assert_eq!(wire[7] & 0x1F, code);
            let packed_sch = ((wire[7] >> 5) & 0x07) | (((wire[6] >> 1) & 0x07) << 3);
            assert_eq!(packed_sch, sch);

            let dec = WhiteboxSpec::decode(&wire).expect("decode OWBX v1");
            assert_eq!(dec.routing_code(), code);
            assert_eq!(dec.routing_order, order);
            assert_eq!(dec.mid_stack_split, split);
            assert_eq!(dec.active_schematic_id, sch);
            assert_eq!(dec.enabled, spec.enabled);
        }
    }

    // 2. Verify preset enum, stage swap, and token helpers.
    let mut sp = WhiteboxSpec::preset(0);
    sp.set_routing_preset(WhiteboxRoutingPreset::PostPreampEq);
    assert_eq!(sp.routing_code(), ROUTING_CODE_POST_PREAMP_EQ);
    assert_eq!(sp.routing_preset(), WhiteboxRoutingPreset::PostPreampEq);
    assert!(sp.swap_routing_stages(0, 1));
    assert_eq!(sp.routing_code(), ROUTING_CODE_CLASSIC);
    assert_eq!(sp.routing_preset(), WhiteboxRoutingPreset::Classic);

    sp.set_routing_preset(WhiteboxRoutingPreset::MidStack);
    assert_eq!(sp.routing_code(), ROUTING_CODE_MID_STACK);
    assert_eq!(sp.routing_preset(), WhiteboxRoutingPreset::MidStack);
    assert!(sp.swap_routing_stages(1, 2)); // Swapping exits MidStack split into PreStack [0,2,1,3]
    assert!(!sp.mid_stack_split);
    assert_eq!(sp.routing_code(), ROUTING_CODE_PRE_STACK);
    assert_eq!(sp.routing_preset(), WhiteboxRoutingPreset::PreStack);

    for st in 0..4u8 {
        assert_eq!(whitebox_stage_from_token(whitebox_stage_token(st)), Some(st));
    }
    for sch in 0..(BUILTIN_AMP_COUNT as u8) {
        assert_eq!(whitebox_schematic_from_token(whitebox_schematic_token(sch)), Some(sch));
    }

    // 3. Legacy v1 payload with byte[7] == 0 decodes cleanly as Classic [0,1,2,3] + DBLCAL (0).
    let mut legacy = [0u8; OWBX_WIRE_LEN];
    WhiteboxSpec::preset(1).encode(&mut legacy);
    legacy[7] = 0;
    let dec_legacy = WhiteboxSpec::decode(&legacy).expect("decode legacy OWBX");
    assert_eq!(dec_legacy.routing_order, [0, 1, 2, 3]);
    assert!(!dec_legacy.mid_stack_split);
    assert_eq!(dec_legacy.active_schematic_id, 0);
}

#[test]
fn whitebox_cmd_custom_whitebox_disabled_keeps_slot4_active_and_selects_schematic() {
    let mut node = Box::new(FwNode::new());
    node.init_defaults();
    let mut rx = FwSysExReceiver::new();

    // Ensure Slot 4 starts as an AMP block enabled.
    let init_amp_eid = effect_id_for_model(4, BuiltinAmpId::CaliDoubleClean as usize);
    node.set_slot_effect_id(4, init_amp_eid);
    node.set_slot_power(4, true);
    assert!(node.dsp.slots[4].enabled);

    // 1. Enable custom Whitebox with MidStack (24) and CT120 (3).
    let mut custom = WhiteboxSpec::from_builtin(BuiltinAmpId::CitrusRoar120);
    custom.enabled = true;
    custom.set_routing_preset(WhiteboxRoutingPreset::MidStack);
    let mut body = [0u8; 1 + OWBX_WIRE_LEN];
    body[0] = 1;
    let mut wire = [0u8; OWBX_WIRE_LEN];
    custom.encode(&mut wire);
    body[1..].copy_from_slice(&wire);
    let req = build_request_sysex(0, CMD_CUSTOM_WHITEBOX, &body, 1);
    let _ = rx.process_sysex(&mut node, &req, |_| {});
    assert!(node.dsp.whitebox.spec.enabled);
    assert!(node.dsp.slots[4].enabled);
    assert_eq!(node.dsp.whitebox.spec.routing_code(), ROUTING_CODE_MID_STACK);

    // 2. Disable custom Whitebox (enabled = false) with active_schematic_id = SOL100 (4):
    //    Slot 4 MUST STAY ENABLED and switch to SOL100 built-in schematic!
    custom.enabled = false;
    custom.active_schematic_id = BuiltinAmpId::SoloLead100 as u8;
    custom.encode(&mut wire);
    body[1..].copy_from_slice(&wire);
    let req2 = build_request_sysex(0, CMD_CUSTOM_WHITEBOX, &body, 2);
    let _ = rx.process_sysex(&mut node, &req2, |_| {});

    assert!(!node.dsp.whitebox.spec.enabled, "custom whitebox must be bypassed");
    assert!(
        node.dsp.slots[4].enabled,
        "Slot 4 MUST remain enabled so the built-in schematic amp runs!"
    );
    assert_eq!(
        node.active_preset[0x84 + 4 * 0x44],
        1,
        "active_preset Slot 4 power byte must remain 1"
    );
    assert_eq!(
        effect_model_from_id(node.dsp.slots[4].effect_id, 4),
        BuiltinAmpId::SoloLead100 as usize,
        "Slot 4 built-in schematic amp must sync to active_schematic_id"
    );
}

#[test]
#[ignore = "requires physical GP-150 connected via USB-MIDI"]
fn hw_live_whitebox_upgrade_roundtrip() {
    use opengp150::link::{Link, TargetLink};

    let hw = Link::connect(None).expect("connect to physical GP-150 over USB-MIDI");
    let mut link = TargetLink::Hardware(hw);
    let orig_wb = link.get_whitebox().expect("read initial WhiteboxSpec");
    let orig_p1 = link.read_preset(None).expect("read active preset");
    println!(
        "[ORIG] preset=P{:03} '{}' slot4=(en={}, eid=0x{:08x}) wb=(en={}, schem={}, route={}, mid_split={})",
        orig_p1.slot,
        orig_p1.name,
        orig_p1.modules[4].enabled,
        orig_p1.modules[4].effect_id,
        orig_wb.enabled,
        orig_wb.active_schematic_id,
        orig_wb.routing_code(),
        orig_wb.mid_stack_split
    );

    let test_res = (|| -> Result<(), String> {
        // Test A — Built-in schematic switching & Slot 4 non-bypass (enabled = false).
        let cases = [
            (BuiltinAmpId::CaliDoubleClean, "DBLCAL"),
            (BuiltinAmpId::CitrusRoar120, "CT120"),
            (BuiltinAmpId::BritStack800, "STK800"),
            (BuiltinAmpId::DualTreadCh3, "TRDCH3"),
        ];
        for (amp_id, label) in cases {
            let id = amp_id as u8;
            let mut spec = WhiteboxSpec::from_builtin(amp_id);
            spec.enabled = false;
            spec.active_schematic_id = id;
            let ack = link
                .set_whitebox(&spec)
                .map_err(|e| format!("set_whitebox builtin {label}: {e}"))?;
            if ack.enabled {
                return Err(format!("builtin {label}: ack.enabled expected false, got true"));
            }
            if ack.active_schematic_id != id {
                return Err(format!(
                    "builtin {label}: ack.active_schematic_id expected {id}, got {}",
                    ack.active_schematic_id
                ));
            }
            let rb = link
                .get_whitebox()
                .map_err(|e| format!("get_whitebox builtin {label}: {e}"))?;
            if rb.enabled || rb.active_schematic_id != id {
                return Err(format!(
                    "builtin {label}: readback mismatch (en={}, schem={})",
                    rb.enabled, rb.active_schematic_id
                ));
            }
            let p = link
                .read_preset(None)
                .map_err(|e| format!("read_preset builtin {label}: {e}"))?;
            let expected_eid = effect_id_for_model(4, id as usize);
            if !p.modules[4].enabled {
                return Err(format!("builtin {label}: Slot 4 was bypassed when enabled=false!"));
            }
            if p.modules[4].effect_id != expected_eid {
                return Err(format!(
                    "builtin {label}: Slot 4 effect_id expected 0x{expected_eid:08x}, got 0x{:08x}",
                    p.modules[4].effect_id
                ));
            }
            println!(
                "[TEST A OK] {label} (id={id}): wb.en=false schem={id} slot4.en=true eid=0x{:08x}",
                p.modules[4].effect_id
            );
        }

        // Test B — Custom Whitebox routing presets & stage reorder (enabled = true).
        let mut custom = WhiteboxSpec::from_builtin(BuiltinAmpId::BritStack800);
        custom.enabled = true;
        let routing_cases = [
            (WhiteboxRoutingPreset::MidStack, "MidStack", true),
            (WhiteboxRoutingPreset::PreStack, "PreStack", false),
            (WhiteboxRoutingPreset::PostPreampEq, "PostPreampEq", false),
        ];
        for (preset, label, expect_split) in routing_cases {
            custom.set_routing_preset(preset);
            let want_order = custom.routing_order;
            let want_code = custom.routing_code();
            let ack = link
                .set_whitebox(&custom)
                .map_err(|e| format!("set_whitebox custom {label}: {e}"))?;
            if !ack.enabled
                || ack.mid_stack_split != expect_split
                || ack.routing_order != want_order
                || ack.routing_code() != want_code
            {
                return Err(format!(
                    "custom {label}: ack mismatch (en={}, split={}, order={:?}, code={})",
                    ack.enabled,
                    ack.mid_stack_split,
                    ack.routing_order,
                    ack.routing_code()
                ));
            }
            let rb = link
                .get_whitebox()
                .map_err(|e| format!("get_whitebox custom {label}: {e}"))?;
            if !rb.enabled
                || rb.mid_stack_split != expect_split
                || rb.routing_order != want_order
                || rb.routing_code() != want_code
            {
                return Err(format!(
                    "custom {label}: readback mismatch (en={}, split={}, order={:?}, code={})",
                    rb.enabled,
                    rb.mid_stack_split,
                    rb.routing_order,
                    rb.routing_code()
                ));
            }
            println!(
                "[TEST B OK] custom {label}: code={} split={} order={:?}",
                rb.routing_code(),
                rb.mid_stack_split,
                rb.routing_order
            );
        }

        // Sample live DSP telemetry while Custom Whitebox (PostPreampEq) is active.
        let t0 = link.custom_telemetry().map_err(|e| format!("telemetry t0: {e}"))?;
        std::thread::sleep(std::time::Duration::from_millis(250));
        let t1 = link.custom_telemetry().map_err(|e| format!("telemetry t1: {e}"))?;
        let hw_diag = link.audio_hw_diag().map_err(|e| format!("audio_hw_diag: {e}"))?;
        let nd = link.read_nam_diag().map_err(|e| format!("read_nam_diag: {e}"))?;
        let rec = hw_diag[1];
        let delta_blocks = t1.sai_blocks.wrapping_sub(t0.sai_blocks);
        println!(
            "[LIVE DSP] sai_blocks={} (+{delta_blocks} in 250ms) rec={rec} overrun_skips={} cpu={:.1}% wb_cycles={} isr_cyc={}/{} peak={}",
            t1.sai_blocks,
            nd.overrun_skips,
            t1.dsp_load_pct,
            nd.wb_cycles,
            nd.isr_cycles,
            1_056_000,
            nd.isr_peak_cycles
        );
        if delta_blocks == 0 {
            return Err("sai_blocks did not advance while Custom Whitebox was active".to_string());
        }
        if rec != 0 || nd.overrun_skips != 0 {
            return Err(format!(
                "DMA overrun detected (rec={rec}, overrun_skips={})",
                nd.overrun_skips
            ));
        }
        if nd.wb_cycles == 0 {
            return Err("wb_cycles == 0 while Custom Whitebox was active on Slot 4".to_string());
        }
        Ok(())
    })();

    // Always restore original Whitebox & Slot 4 state before asserting test_res.
    let restore_res = (|| -> Result<(), String> {
        let mut restore_wb = orig_wb.clone();
        if !restore_wb.enabled && opengp150_core::effect_category_from_id(orig_p1.modules[4].effect_id, 4) == 4 {
            restore_wb.active_schematic_id = effect_model_from_id(orig_p1.modules[4].effect_id, 4)
                .min(BUILTIN_AMP_COUNT - 1) as u8;
        }
        let _ = link.set_whitebox(&restore_wb)?;
        let cur_p = link.read_preset(None)?;
        if cur_p.modules[4].effect_id != orig_p1.modules[4].effect_id {
            link.select_fx(4, orig_p1.modules[4].effect_id)?;
        }
        if cur_p.modules[4].enabled != orig_p1.modules[4].enabled {
            link.set_fx_power(4, orig_p1.modules[4].enabled)?;
        }
        let final_wb = link.get_whitebox()?;
        if final_wb.enabled != restore_wb.enabled
            || final_wb.active_schematic_id != restore_wb.active_schematic_id
            || final_wb.routing_order != restore_wb.routing_order
            || final_wb.mid_stack_split != restore_wb.mid_stack_split
        {
            return Err(format!(
                "final Whitebox restore mismatch: got (en={}, schem={}, order={:?}, split={})",
                final_wb.enabled,
                final_wb.active_schematic_id,
                final_wb.routing_order,
                final_wb.mid_stack_split
            ));
        }
        let final_p = link.read_preset(None)?;
        if final_p.modules[4].effect_id != orig_p1.modules[4].effect_id
            || final_p.modules[4].enabled != orig_p1.modules[4].enabled
        {
            return Err(format!(
                "final Slot 4 restore mismatch: got (en={}, eid=0x{:08x})",
                final_p.modules[4].enabled, final_p.modules[4].effect_id
            ));
        }
        println!(
            "[RESTORED] slot4=(en={}, eid=0x{:08x}) wb=(en={}, schem={}, route={}, mid_split={})",
            final_p.modules[4].enabled,
            final_p.modules[4].effect_id,
            final_wb.enabled,
            final_wb.active_schematic_id,
            final_wb.routing_code(),
            final_wb.mid_stack_split
        );
        Ok(())
    })();

    if let Err(e) = test_res {
        panic!("live whitebox test failed (restore={restore_res:?}): {e}");
    }
    restore_res.expect("restore original user Whitebox/Slot 4 state");
}

#[test]
#[ignore = "writes updated Punky preset to live P006 on connected GP-150"]
fn hw_update_p006_punky_preset() {
    use opengp150::link::{Link, TargetLink};

    let mut target = Box::new(FwNode::new());
    target.seed_opening_preset = true;
    target.init_defaults();
    let p_order = target.dsp.order;
    let p_slots = target.dsp.slots;

    let hw = Link::connect(None).expect("connect to physical GP-150 over USB-MIDI");
    let mut link = TargetLink::Hardware(hw);

    // Confirm P001 is untouched before we begin.
    let p1_before = link.read_preset(Some(1)).expect("read P001 before");
    assert_eq!(p1_before.name, "OpenGP150 Bank", "P001 must remain user's bank");

    // Switch live active preset to P006 and push Punky chain/effects/params/power.
    let _ = link.read_preset(Some(6)).expect("select live P006");
    link.set_chain_order(&p_order).expect("set_chain_order P006");
    for s in 0..12usize {
        let slot = &p_slots[s];
        link.select_fx(s as u8, slot.effect_id)
            .expect("select_fx on P006");
        link.set_fx_power(s as u8, slot.enabled)
            .expect("set_fx_power on P006");
        for p_idx in 0..opengp150_core::MAX_SLOT_PARAMS {
            let v = slot.params[p_idx];
            if v.is_finite() {
                link.set_fx_param(s as u8, slot.effect_id, p_idx as u8, v)
                    .expect("set_fx_param on P006");
            }
        }
    }
    link.save_preset(6, "Punky").expect("save_preset P006");

    // Read back P006 and verify key Pop-Punk 57+121 fields.
    let p6 = link.read_preset(Some(6)).expect("read back P006");
    assert_eq!(p6.name, "Punky");
    assert!(!p6.modules[2].enabled, "DST (Green 808) should default OFF");
    assert!(p6.modules[4].enabled && p6.modules[4].effect_id == 0xE40C_0001, "AMIX ON");
    assert_eq!(p6.modules[4].params[0] as u8, 2, "AMIX Src A = BritStack800");
    assert_eq!(p6.modules[4].params[6] as u8, 7, "AMIX Src B = DualTreadCh3");
    assert!(p6.modules[6].enabled && p6.modules[6].effect_id == 0xE406_0001, "CAB ON");
    assert_eq!(p6.modules[6].params[6] as u8, 3, "CAB = Oversized4x12");
    assert_eq!(p6.modules[6].params[7] as u8, 0, "Mic A = Dyn 57");
    assert_eq!(p6.modules[6].params[10] as u8, 1, "Mic B = Rib 121");
    assert!((p6.modules[6].params[1] - 72.0).abs() < 1.0, "CAB Lo Cut ~72 Hz");
    assert!(p6.modules[7].enabled, "EQ ON");
    assert!(p6.modules[10].enabled, "RVB ON");
    assert!(p6.modules[11].enabled, "VOL ON");

    // Confirm P001 is still completely untouched.
    let p1_after = link.read_preset(Some(1)).expect("read P001 after");
    assert_eq!(p1_after.name, "OpenGP150 Bank", "P001 must remain untouched!");
    assert_eq!(p1_after.modules[4].effect_id, p1_before.modules[4].effect_id);

    // Leave P006 active for immediate playing.
    let _ = link.read_preset(Some(6)).expect("leave P006 active");
    println!(
        "[P006 SAVED OK] name='{}' AMIX=({}+{} @{:.0}%) CAB=(Oversized4x12 57+121 LoCut={:.0}Hz Room={:.0}%) EQ_B1={:+.1}dB P001='{}' intact",
        p6.name,
        p6.modules[4].params[0] as u8,
        p6.modules[4].params[6] as u8,
        p6.modules[4].params[12],
        p6.modules[6].params[1],
        p6.modules[6].params[14],
        p6.modules[7].params[2],
        p1_after.name
    );
}
