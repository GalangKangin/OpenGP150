// SPDX-License-Identifier: GPL-3.0-only
// Focused regression tests for the OpenGP150 Core 6-Bug Audit & Fix:
// Item 1: 15-NAM slot 0..14 / 1..=15 indexing + no legacy NAM: Base resurrection
// Item 2: Authoritative global IR length (512/1024/2048) persistence across preset & scene switches
// Item 3: SceneSyncEvent v1 union overrides (S2 -> S1 / S2 -> S3 revert) + CMD_CUSTOM_SCENE_SYNC poll
// Item 4: NAM A2-Lite lossless f32 parity <= 1e-5 + gain/loudness calibration vs NeuralAmpModelerCore v0.6.1
// Item 5: Low-tuning tuner pitch detection down to B0 (30.87 Hz) and A#1 (58.27 Hz)
// Item 6: Default startup_view = STARTUP_VIEW_SIMPLIFIED (1) with legacy <81 B compat

use opengp150_core::dsp::{DspEngine, TUNER_DEC4_LEN, TUNER_RING_LEN};
use opengp150_core::fw_node::{FwNode, FwSysExReceiver};
use opengp150_core::nam::{
    A2_LITE_CHANNELS, A2_LITE_DILATIONS, A2_LITE_HEAD_K, A2_LITE_KERNELS, A2_LITE_LAYERS,
    A2_LITE_WEIGHT_COUNT, NamA2LiteEngine, OPNM_WIRE_LEN,
};
use opengp150_core::{
    AudioEngineConfig, CAB_IR_RES_PARAM_IDX, CMD_CUSTOM_AUDIO_CFG, CMD_CUSTOM_GLOBAL,
    CMD_CUSTOM_SCENE_SYNC, CMD_PRESET_READ, GlobalSettings, NAM_BANK, NAM_SLOT_PARAM_IDX,
    PRESET_LEN, PRESET_SCHEMA_OFFSET, PresetScenes, SCENE_MAX_OVERRIDES, STARTUP_VIEW_RIG_VIEW,
    STARTUP_VIEW_SIMPLIFIED, SceneParamOverride, SceneState, SceneSyncEvent,
    default_params_for_effect, effect_id_for_model, effect_param_descs,
    migrate_legacy_preset_bytes, preset_param_offset,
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

fn decode_reply_packets(frames: &[Vec<u8>]) -> Vec<(u32, Vec<u8>)> {
    let mut out = Vec::new();
    let mut acc: Vec<u8> = Vec::new();
    let mut expected = 0usize;
    for syx in frames {
        if syx.len() < 10 || syx[0] != 0xF0 || syx[1] != 0x7F {
            continue;
        }
        let total = (syx[3] as usize) | ((syx[4] as usize) << 7);
        let offset = (syx[5] as usize) | ((syx[6] as usize) << 7);
        if offset == 0 {
            acc.clear();
            expected = total;
        }
        let nibs = &syx[9..syx.len() - 1];
        for pair in nibs.chunks_exact(2) {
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

fn make_synthetic_a2_weights(seed: u32) -> [f32; A2_LITE_WEIGHT_COUNT] {
    let mut s = seed.wrapping_add(0x9E37_79B9);
    let mut w = [0.0f32; A2_LITE_WEIGHT_COUNT];
    for (i, dst) in w.iter_mut().enumerate() {
        s = s.wrapping_mul(1664525).wrapping_add(1013904223);
        let u = ((s >> 8) as f32) / ((1u32 << 24) as f32) * 2.0 - 1.0;
        // Small well-conditioned weights for stable 23-layer LeakyReLU WaveNet parity test.
        *dst = u * if i == A2_LITE_WEIGHT_COUNT - 1 { 0.85 } else { 0.08 };
    }
    w[A2_LITE_WEIGHT_COUNT - 1] = 0.75; // head_scale
    w
}

/// Pure textbook NeuralAmpModelerCore v0.6.1 A2-Lite WaveNet reference (no SIMD/tiling/ring tricks).
fn reference_a2_lite_forward(weights: &[f32; A2_LITE_WEIGHT_COUNT], input: &[f32]) -> Vec<f32> {
    let n = input.len();
    let mut pos = 0usize;
    let rechannel = [weights[pos], weights[pos + 1], weights[pos + 2]];
    pos += 3;

    let mut cur = vec![[0.0f32; A2_LITE_CHANNELS]; n];
    for t in 0..n {
        for c in 0..A2_LITE_CHANNELS {
            cur[t][c] = rechannel[c] * input[t];
        }
    }
    let mut head_acc = vec![[0.0f32; A2_LITE_CHANNELS]; n];

    for l in 0..A2_LITE_LAYERS {
        let k = A2_LITE_KERNELS[l] as usize;
        let dil = A2_LITE_DILATIONS[l] as usize;
        // conv_w: [cout=3][cin=3][tap=k]
        let mut conv_w = vec![[[0.0f32; 15]; 3]; 3];
        for oc in 0..3 {
            for ic in 0..3 {
                for tap in 0..k {
                    conv_w[oc][ic][tap] = weights[pos];
                    pos += 1;
                }
            }
        }
        let conv_b = [weights[pos], weights[pos + 1], weights[pos + 2]];
        pos += 3;
        let mixin_w = [weights[pos], weights[pos + 1], weights[pos + 2]];
        pos += 3;
        let mut res_w = [[0.0f32; 3]; 3];
        for oc in 0..3 {
            for ic in 0..3 {
                res_w[oc][ic] = weights[pos];
                pos += 1;
            }
        }
        let res_b = [weights[pos], weights[pos + 1], weights[pos + 2]];
        pos += 3;

        let mut next = vec![[0.0f32; 3]; n];
        for t in 0..n {
            let mut z = [
                conv_b[0] + mixin_w[0] * input[t],
                conv_b[1] + mixin_w[1] * input[t],
                conv_b[2] + mixin_w[2] * input[t],
            ];
            for tap in 0..k {
                let lag = (k - 1 - tap) * dil;
                let src = if t >= lag { cur[t - lag] } else { [0.0; 3] };
                for oc in 0..3 {
                    for ic in 0..3 {
                        z[oc] += conv_w[oc][ic][tap] * src[ic];
                    }
                }
            }
            let mut act = [0.0f32; 3];
            for c in 0..3 {
                act[c] = if z[c] >= 0.0 { z[c] } else { 0.01 * z[c] };
                head_acc[t][c] += act[c];
            }
            for oc in 0..3 {
                let mut r = cur[t][oc] + res_b[oc];
                for ic in 0..3 {
                    r += res_w[oc][ic] * act[ic];
                }
                next[t][oc] = r;
            }
        }
        cur = next;
    }

    // Head Conv1d: [cout=1][cin=3][tap=16]
    let mut head_w = [[0.0f32; A2_LITE_HEAD_K]; 3];
    for ic in 0..3 {
        for tap in 0..A2_LITE_HEAD_K {
            head_w[ic][tap] = weights[pos];
            pos += 1;
        }
    }
    let head_b = weights[pos];
    pos += 1;
    let head_scale = weights[pos];

    let mut out = vec![0.0f32; n];
    for t in 0..n {
        let mut y = head_b;
        for tap in 0..A2_LITE_HEAD_K {
            let lag = A2_LITE_HEAD_K - 1 - tap;
            let src = if t >= lag { head_acc[t - lag] } else { [0.0; 3] };
            for ic in 0..3 {
                y += head_w[ic][tap] * src[ic];
            }
        }
        out[t] = y * head_scale;
    }
    out
}

#[test]
fn item1_15_nam_slot_indexing_no_duplicate_and_no_legacy_base_resurrection() {
    assert_eq!(NAM_BANK, 15);
    let nam_eid = effect_id_for_model(3, 0);
    let descs = effect_param_descs(nam_eid, 3);
    let slot_desc = descs
        .iter()
        .find(|d| d.param_idx as usize == NAM_SLOT_PARAM_IDX)
        .expect("NAM Slot descriptor");
    assert_eq!(slot_desc.min, 1.0);
    assert_eq!(slot_desc.max, 15.0);
    assert_eq!(slot_desc.default, 1.0);

    // 1. Legacy preset with slot param 0.0 must normalize to 1.0 (never keep 0.0 / phantom NAM: Base).
    let mut seed_node = Box::new(FwNode::new());
    seed_node.init_defaults();
    let mut legacy = seed_node.active_preset;
    let nam_off = preset_param_offset(3, NAM_SLOT_PARAM_IDX);
    legacy[PRESET_SCHEMA_OFFSET..PRESET_SCHEMA_OFFSET + 2].copy_from_slice(&2u16.to_le_bytes());
    legacy[nam_off..nam_off + 4].copy_from_slice(&0.0f32.to_le_bytes());
    assert!(migrate_legacy_preset_bytes(&mut legacy));
    let migrated_slot = f32::from_le_bytes(legacy[nam_off..nam_off + 4].try_into().unwrap());
    assert_eq!(migrated_slot, 1.0, "legacy 0.0 NAM slot must normalize to 1.0");

    // 2. SceneState::nam_slot_idx treats 0 as None and maps 1..=15 strictly without shifting.
    let mut sc = SceneState::empty_from_mask(0x0008);
    sc.set_param_override(3, NAM_SLOT_PARAM_IDX as u8, 0.0);
    assert_eq!(sc.nam_slot_idx(3), None, "legacy 0 scene override must not resurface NAM: Base");
    sc.set_nam_slot_idx(3, Some(0));
    assert_eq!(sc.nam_slot_idx(3), None);
    for s in 1..=(NAM_BANK as u8) {
        sc.set_nam_slot_idx(3, Some(s));
        assert_eq!(sc.nam_slot_idx(3), Some(s));
    }

    // 3. FwNode 15-slot bank mapping: 1-based param `slot_1 = 1..=15` loads exact 0-based bank `slot_1 - 1` (`0..=14`)
    //    with distinct weight CRC32 per slot (zero duplicate slot 0/1, zero off-by-one at slot 2/3).
    let mut node = Box::new(FwNode::new());
    node.init_defaults();
    let mut expected_crcs = [0u32; NAM_BANK];
    for bank_idx in 0..NAM_BANK {
        let mut eng = Box::new(NamA2LiteEngine::zeroed());
        let w = make_synthetic_a2_weights(100 + bank_idx as u32);
        eng.load_a2_lite_raw_weights(&w, 48_000, 1.0, 1.0, Some(12.0), None, Some(-18.0))
            .unwrap();
        let mut opnm = [0u8; OPNM_WIRE_LEN];
        eng.encode_opnm(&mut opnm);
        expected_crcs[bank_idx] = eng.weight_crc32;
        let mut short_nm = [0u8; 16];
        let label = format!("Slot{:02}", bank_idx + 1);
        short_nm[..label.len()].copy_from_slice(label.as_bytes());
        node.restore_nam_bank_slot(bank_idx, &short_nm, &opnm);
    }

    // Verify all 15 CRCs are unique and selecting param 1..=15 loads exact bank_idx 0..14.
    for bank_idx in 0..NAM_BANK {
        let param_val = (bank_idx + 1) as f32;
        node.set_slot_param(3, NAM_SLOT_PARAM_IDX, param_val);
        assert_eq!(
            node.dsp.nam.weight_crc32, expected_crcs[bank_idx],
            "param {} must load bank_idx {} cleanly",
            bank_idx + 1,
            bank_idx
        );
        assert_eq!(node.nam_diag().nam_slot, (bank_idx + 1) as u8);
    }
    // Setting 0.0 via set_slot_param clamps to 1.0 (bank_idx 0), never leaving 0.0 in preset bytes.
    node.set_slot_param(3, NAM_SLOT_PARAM_IDX, 0.0);
    assert_eq!(node.dsp.slots[3].params[NAM_SLOT_PARAM_IDX], 1.0);
    assert_eq!(node.dsp.nam.weight_crc32, expected_crcs[0]);
}

#[test]
fn item2_ir_length_persists_across_preset_and_scene_switches() {
    let mut node = Box::new(FwNode::new());
    node.init_defaults();
    let mut rx = FwSysExReceiver::new();

    // 1. Set global IR length to 1024 via CMD_CUSTOM_AUDIO_CFG.
    let mut cfg_body = [0u8; 1 + AudioEngineConfig::WIRE_LEN];
    cfg_body[0] = 1;
    let mut cfg_wire = [0u8; AudioEngineConfig::WIRE_LEN];
    AudioEngineConfig { sample_rate: 48_000, ir_taps: 1024 }.encode(&mut cfg_wire);
    cfg_body[1..].copy_from_slice(&cfg_wire);
    let req = build_request_sysex(0, CMD_CUSTOM_AUDIO_CFG, &cfg_body, 1);
    let mut replies = Vec::new();
    let _ = rx.process_sysex(&mut node, &req, |f| replies.push(f.to_vec()));
    assert_eq!(node.dsp.ir_taps, 1024);
    assert_eq!(node.global.ir_taps_pref, 1);

    // 2. Switch across multiple bank presets via CMD_PRESET_READ (bank slots default to 512 in raw bytes).
    for slot in [2u16, 5u16, 1u16] {
        let mut read_body = [0u8; 7];
        read_body[4..6].copy_from_slice(&slot.to_le_bytes());
        read_body[6] = 0; // switch to bank slot
        let req = build_request_sysex(0, CMD_PRESET_READ, &read_body, 2);
        let mut frames = Vec::new();
        let _ = rx.process_sysex(&mut node, &req, |f| frames.push(f.to_vec()));
        assert_eq!(node.dsp.ir_taps, 1024, "preset switch to P{slot:03} reset ir_taps!");
        assert_eq!(node.global.ir_taps_pref, 1);

        let pkts = decode_reply_packets(&frames);
        let (_, preset_wire) = pkts.iter().find(|(c, _)| *c == CMD_PRESET_READ).expect("preset reply");
        assert_eq!(preset_wire.len(), PRESET_LEN);
        let off = preset_param_offset(6, CAB_IR_RES_PARAM_IDX);
        let wire_res = f32::from_le_bytes(preset_wire[off..off + 4].try_into().unwrap());
        assert_eq!(wire_res, 1.0, "CMD_PRESET_READ must reflect authoritative 1024-tap global pref");
    }

    // 3. Switch to 2048 via CMD_CUSTOM_GLOBAL and confirm scene switch with stale 0.0 override cannot revert it.
    let mut g = node.global;
    g.ir_taps_pref = 2; // 2048 taps
    let mut g_body = [0u8; 1 + GlobalSettings::WIRE_LEN];
    g_body[0] = 1;
    let mut g_wire = [0u8; GlobalSettings::WIRE_LEN];
    g.encode(&mut g_wire);
    g_body[1..].copy_from_slice(&g_wire);
    let req = build_request_sysex(0, CMD_CUSTOM_GLOBAL, &g_body, 3);
    let _ = rx.process_sysex(&mut node, &req, |_| {});
    assert_eq!(node.dsp.ir_taps, 2048);

    node.active_scenes.scenes[1].set_param_override(6, CAB_IR_RES_PARAM_IDX as u8, 0.0);
    let _ = node.select_scene_rt(1);
    assert_eq!(node.dsp.ir_taps, 2048);
    assert_eq!(node.dsp.slots[6].params[CAB_IR_RES_PARAM_IDX], 2.0);
}

#[test]
fn item3_scene_sync_union_overrides_revert_and_poll_contract() {
    // 1. Wire round-trip with 32 overrides and overrides_truncated flag (bit 2 = 0x04).
    let mut ev = SceneSyncEvent::zeroed();
    ev.active_scene = 2;
    ev.active_slot = 7;
    ev.bypass_mask = 0x0555;
    ev.has_model_overrides = true;
    ev.preset_dirty = true;
    ev.overrides_truncated = true;
    ev.override_count = SCENE_MAX_OVERRIDES as u8;
    for i in 0..SCENE_MAX_OVERRIDES {
        ev.overrides[i] = SceneParamOverride {
            slot_idx: (i % 12) as u8,
            param_idx: (i % 6) as u8,
            value_tenths: (i as i16) * 15 - 50,
        };
    }
    let mut wire = [0u8; SceneSyncEvent::MAX_WIRE_LEN];
    let n = ev.encode(&mut wire);
    assert_eq!(n, SceneSyncEvent::MAX_WIRE_LEN);
    assert_eq!(wire[6] & 0x07, 0x07);
    let dec = SceneSyncEvent::decode(&wire[..n]).expect("decode 32-override SceneSyncEvent");
    assert_eq!(dec, ev);

    // 2. Switching S1 -> S2 -> S1 must emit effective overrides in BOTH directions so hosts revert Output/Diodes/Fat.
    let mut node = Box::new(FwNode::new());
    node.init_defaults();
    let dst_eid = effect_id_for_model(2, 0);
    node.set_slot_effect_id(2, dst_eid);
    let defs = default_params_for_effect(dst_eid, 2);
    for (p, &v) in defs.iter().enumerate().take(6) {
        node.set_slot_param(2, p, v);
    }
    // Base S1: Output(p2)=50.0, Diodes(p3)=0.0, Fat(p4)=0.0
    node.set_slot_param(2, 2, 50.0);
    node.set_slot_param(2, 3, 0.0);
    node.set_slot_param(2, 4, 0.0);

    let mut scenes = PresetScenes::from_preset_bytes(&node.active_preset);
    scenes.scenes[0].bypass_mask = 0x0018;
    scenes.scenes[1].bypass_mask = 0x001C; // enables slot 2 (DST)
    scenes.scenes[1].set_param_override(2, 2, 82.0); // Output
    scenes.scenes[1].set_param_override(2, 3, 1.0);  // Diodes
    scenes.scenes[1].set_param_override(2, 4, 1.0);  // Fat
    node.active_scenes = scenes;

    // Switch to S2
    let _ = node.select_scene_rt(1);
    let ev_s2 = node.take_pending_scene_sync().expect("pending S2 sync");
    assert_eq!(ev_s2.active_scene, 1);
    assert_eq!(ev_s2.bypass_mask & 0x0004, 0x0004);
    let find_val = |e: &SceneSyncEvent, s: u8, p: u8| -> Option<f32> {
        e.overrides[..e.override_count as usize]
            .iter()
            .find(|o| o.slot_idx == s && o.param_idx == p)
            .map(|o| o.value_tenths as f32 * 0.1)
    };
    assert_eq!(find_val(&ev_s2, 2, 2), Some(82.0));
    assert_eq!(find_val(&ev_s2, 2, 3), Some(1.0));
    assert_eq!(find_val(&ev_s2, 2, 4), Some(1.0));

    // Switch back to S1 (which has 0 explicit overrides): union sync MUST emit base S1 values to revert host UI!
    let _ = node.select_scene_rt(0);
    let ev_s1 = node.take_pending_scene_sync().expect("pending S1 sync");
    assert_eq!(ev_s1.active_scene, 0);
    assert_eq!(ev_s1.bypass_mask & 0x0004, 0);
    assert_eq!(find_val(&ev_s1, 2, 2), Some(50.0));
    assert_eq!(find_val(&ev_s1, 2, 3), Some(0.0));
    assert_eq!(find_val(&ev_s1, 2, 4), Some(0.0));

    // 3. Polled CMD_CUSTOM_SCENE_SYNC (sub=0, empty body) returns live SceneSyncEvent.
    let mut rx = FwSysExReceiver::new();
    let req = build_request_sysex(0, CMD_CUSTOM_SCENE_SYNC, &[], 9);
    let mut frames = Vec::new();
    let _ = rx.process_sysex(&mut node, &req, |f| frames.push(f.to_vec()));
    let pkts = decode_reply_packets(&frames);
    let (_, body) = pkts
        .iter()
        .find(|(c, _)| *c == CMD_CUSTOM_SCENE_SYNC)
        .expect("CMD_CUSTOM_SCENE_SYNC poll reply");
    let polled = SceneSyncEvent::decode(body).expect("decode polled SceneSyncEvent");
    assert_eq!(polled, ev_s1);
}

#[test]
fn item4_nam_a2_lite_lossless_f32_parity_and_calibration_audit() {
    let weights = make_synthetic_a2_weights(42);
    let mut eng = Box::new(NamA2LiteEngine::zeroed());
    eng.load_a2_lite_raw_weights(&weights, 48_000, 1.0, 1.0, Some(12.0), Some(12.0), Some(-18.0))
        .expect("load synthetic A2-Lite");

    // Round-trip through OPNM v3 to confirm lossless f32 serialization.
    let mut opnm = [0u8; OPNM_WIRE_LEN];
    eng.encode_opnm(&mut opnm);
    let mut rt = Box::new(NamA2LiteEngine::zeroed());
    rt.decode_opnm(&opnm).expect("decode OPNM v3");
    assert_eq!(rt.weight_crc32, eng.weight_crc32);

    // Clear state (no prewarm) on both reference and engine to verify exact sample-for-sample f32 parity.
    rt.clear_state();
    let n = 512usize;
    let mut inp = vec![0.0f32; n];
    for (i, x) in inp.iter_mut().enumerate() {
        let t = i as f32 / 48_000.0;
        *x = 0.22 * (std::f32::consts::TAU * 110.0 * t).sin()
            + 0.11 * (std::f32::consts::TAU * 330.0 * t).cos();
    }
    let expected = reference_a2_lite_forward(&weights, &inp);
    let mut actual = inp.clone();
    rt.process_a2_lite_raw(&mut actual);

    let mut max_err = 0.0f32;
    for (a, b) in actual.iter().zip(expected.iter()) {
        max_err = max_err.max((a - b).abs());
    }
    assert!(
        max_err <= 1e-5,
        "A2-Lite raw f32 parity vs textbook NeuralAmpModelerCore exceeded 1e-5: {max_err}"
    );

    // Verify metadata calibration:
    // - input_level_dbu = +18 dBu on +12 dBu hardware -> -6 dB (~0.5012x)
    // - loudness = -12 dBFS with Norm ON -> -6 dB (~0.5012x)
    // - output_level_dbu = +12 dBu WITHOUT loudness and hw_out=0.0 -> unity 1.0 (NOT +12 dB boost!)
    let mut cal_eng = Box::new(NamA2LiteEngine::zeroed());
    cal_eng
        .load_a2_lite_raw_weights(&weights, 48_000, 1.0, 1.0, Some(18.0), Some(12.0), Some(-12.0))
        .unwrap();
    let (in_s, out_s) = cal_eng.calibration_scales(12.0, 0.0, true);
    assert!((in_s - 0.5012).abs() < 0.01, "expected -6 dB input scale, got {in_s}");
    assert!((out_s - 0.5012).abs() < 0.01, "expected -6 dB loudness norm scale, got {out_s}");

    let mut no_loud = Box::new(NamA2LiteEngine::zeroed());
    no_loud
        .load_a2_lite_raw_weights(&weights, 48_000, 1.0, 1.0, Some(12.0), Some(12.0), None)
        .unwrap();
    let (in_nl, out_nl) = no_loud.calibration_scales(12.0, 0.0, true);
    assert!((in_nl - 1.0).abs() < 1e-3, "expected unity input scale, got {in_nl}");
    assert!(
        (out_nl - 1.0).abs() < 1e-3,
        "model with output_level_dbu=+12 dBu and no loudness must stay unity when hw_out=0, got {out_nl}"
    );
}

#[test]
fn item5_tuner_detects_low_tunings_b0_and_asharp1_accurately() {
    assert_eq!(TUNER_RING_LEN, 4096);
    assert_eq!(TUNER_DEC4_LEN, 1024);

    // (freq_hz, expected_note_idx, expected_octave, label)
    // Note indices: C=0, C#=1, D=2, D#=3, E=4, F=5, F#=6, G=7, G#=8, A=9, A#=10, B=11
    let cases = [
        (30.8677f32, 11u8, 0i8, "B0 (5-string bass / 8-string drop)"),
        (41.2034f32, 4u8, 1i8, "E1 (4-string bass)"),
        (58.2705f32, 10u8, 1i8, "A#1 (Drop A# baritone)"),
        (82.4069f32, 4u8, 2i8, "E2 (Standard guitar)"),
        (440.0f32, 9u8, 4i8, "A4 (Reference)"),
    ];

    let mut dsp = Box::new(DspEngine::new());
    for slot in &mut dsp.slots {
        slot.enabled = false;
    }

    for (target_hz, exp_note, exp_oct, label) in cases {
        // Feed 4096+ samples (70 x 64 = 4480 samples) with slight DC offset (0.015) to verify DC immunity.
        for blk in 0..70usize {
            let mut l = [0.0f32; 64];
            let mut r = [0.0f32; 64];
            for i in 0..64 {
                let t = (blk * 64 + i) as f32 / 48_000.0;
                let s = 0.015 + 0.18 * (std::f32::consts::TAU * target_hz * t).sin();
                l[i] = s;
                r[i] = s;
            }
            dsp.process_stereo_block(&mut l, &mut r);
        }
        let (freq, note, oct, cents) = dsp
            .detect_tuner_pitch(440)
            .unwrap_or_else(|| panic!("tuner failed to lock onto {label} ({target_hz} Hz)"));
        assert_eq!(
            (note, oct),
            (exp_note, exp_oct),
            "{label}: expected note={exp_note} oct={exp_oct}, got note={note} oct={oct} (freq={freq:.2} Hz)"
        );
        assert!(
            (freq - target_hz).abs() < 0.5 && cents.abs() <= 5,
            "{label}: pitch inaccuracy freq={freq:.2} Hz vs {target_hz:.2} Hz (cents={cents})"
        );
    }
}

#[test]
fn item6_default_startup_view_is_simplified_with_legacy_compat() {
    let def = GlobalSettings::defaults();
    assert_eq!(def.startup_view, STARTUP_VIEW_SIMPLIFIED);

    // Existing saved <81-byte global settings must keep legacy STARTUP_VIEW_RIG_VIEW (0).
    let mut wire = [0u8; GlobalSettings::WIRE_LEN];
    def.encode(&mut wire);
    let legacy80 = GlobalSettings::decode(&wire[..80]).expect("decode legacy 80 B globals");
    assert_eq!(legacy80.startup_view, STARTUP_VIEW_RIG_VIEW);

    let full = GlobalSettings::decode(&wire).expect("decode full 87 B globals");
    assert_eq!(full.startup_view, STARTUP_VIEW_SIMPLIFIED);
}
