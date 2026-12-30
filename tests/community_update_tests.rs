// SPDX-License-Identifier: GPL-3.0-only
// OpenGP150 Wave 3 Community Update regression, Pitch FX & 16-amp DI audit tests.

use std::fs;
use std::path::PathBuf;

use opengp150::ble::{ble_chunk_size, pack_ble_midi_packets};
use opengp150::emulator::render_emulator_screen_for_test;
use opengp150_core::dsp::DspEngine;
use opengp150_core::fs_ctrl::{
    FS_BIT_A, FS_BIT_B, FS_HOLD_MS, FootswitchCtrl, FsAction, FsContext,
};
use opengp150_core::lcd_ui::{LCD_HEIGHT, LCD_WIDTH, amp_category_tag};
use opengp150_core::whitebox::{
    BUILTIN_AMP_COUNT, BUILTIN_AMP_METAS, OWBX_WIRE_LEN, WhiteboxEngine, WhiteboxSpec,
    amp_category,
};
use opengp150_core::{
    DEFAULT_ENABLED_FS_MODES, FS_AB_HOLD_CYCLE_MODES, FS_AB_HOLD_DIRECT_LOOPER, GlobalSettings,
    HYBRID_LAYOUT_CLASSIC, HYBRID_LAYOUT_PRESET_FIRST, HYBRID_LAYOUT_SCENE_PRESET,
    default_params_for_effect, effect_id_for_model,
};

const SR: f32 = 48_000.0;
const BLOCK: usize = 64;

fn parse_pcm16_wav(bytes: &[u8]) -> Option<Vec<f32>> {
    if bytes.len() < 44 || &bytes[0..4] != b"RIFF" || &bytes[8..12] != b"WAVE" {
        return None;
    }
    let mut pos = 12usize;
    let mut channels = 1usize;
    let mut data_slice: Option<&[u8]> = None;
    while pos + 8 <= bytes.len() {
        let id = &bytes[pos..pos + 4];
        let sz = u32::from_le_bytes([bytes[pos + 4], bytes[pos + 5], bytes[pos + 6], bytes[pos + 7]])
            as usize;
        pos += 8;
        if pos + sz > bytes.len() {
            break;
        }
        if id == b"fmt " && sz >= 16 {
            channels = u16::from_le_bytes([bytes[pos + 2], bytes[pos + 3]]) as usize;
        } else if id == b"data" {
            data_slice = Some(&bytes[pos..pos + sz]);
            break;
        }
        pos += sz + (sz & 1);
    }
    let data = data_slice?;
    let ch = channels.max(1);
    let frame_bytes = ch * 2;
    let frames = data.len() / frame_bytes;
    let mut out = Vec::with_capacity(frames);
    for f in 0..frames {
        let mut sum = 0.0f32;
        for c in 0..ch {
            let o = f * frame_bytes + c * 2;
            let s = i16::from_le_bytes([data[o], data[o + 1]]) as f32 / 32768.0;
            sum += s;
        }
        out.push(sum / ch as f32);
    }
    Some(out)
}

fn load_di(max_secs: f32) -> (Vec<f32>, bool) {
    let di_path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .map(|p| p.join("_internal_di_samples/guitar-di-48k.wav"));
    let max_frames = ((max_secs * SR) as usize).max(BLOCK * 16);
    if let Some(p) = di_path {
        if let Ok(bytes) = fs::read(p) {
            if let Some(samples) = parse_pcm16_wav(&bytes) {
                let take = samples.len().min(max_frames);
                if take >= BLOCK * 16 {
                    return (samples[..take].to_vec(), true);
                }
            }
        }
    }
    // Deterministic guitar-like chord pluck fallback.
    let freqs = [110.0f32, 164.81, 220.0, 277.18, 329.63];
    let mut out = Vec::with_capacity(max_frames);
    for i in 0..max_frames {
        let t = i as f32 / SR;
        let env = (-(t % 1.0) * 3.0).exp() * (t % 1.0 * 40.0).min(1.0);
        let s: f32 = freqs
            .iter()
            .enumerate()
            .map(|(k, &f)| {
                let ph = std::f32::consts::TAU * f * t;
                (ph.sin() + 0.35 * (2.0 * ph).sin() + 0.15 * (3.0 * ph).sin()) / (1.0 + k as f32 * 0.2)
            })
            .sum();
        out.push((s * env * 0.08).clamp(-0.9, 0.9));
    }
    (out, false)
}

fn goertzel_mag(samples: &[f32], freq: f32) -> f32 {
    let n = samples.len();
    if n == 0 {
        return 0.0;
    }
    let w = std::f32::consts::TAU * freq / SR;
    let coeff = 2.0 * w.cos();
    let mut s1 = 0.0f64;
    let mut s2 = 0.0f64;
    for (i, &x) in samples.iter().enumerate() {
        let win = 0.5 - 0.5 * (std::f32::consts::TAU * i as f32 / (n - 1).max(1) as f32).cos();
        let s0 = (x * win) as f64 + (coeff as f64) * s1 - s2;
        s2 = s1;
        s1 = s0;
    }
    let re = s1 - s2 * (w.cos() as f64);
    let im = s2 * (w.sin() as f64);
    ((re * re + im * im).sqrt() / n as f64) as f32
}

fn dominant_freq(samples: &[f32], f_lo: f32, f_hi: f32, step: f32) -> (f32, f32) {
    let mut best_f = f_lo;
    let mut best_m = -1.0f32;
    let mut f = f_lo;
    while f <= f_hi {
        let m = goertzel_mag(samples, f);
        if m > best_m {
            best_m = m;
            best_f = f;
        }
        f += step;
    }
    (best_f, best_m)
}

#[test]
fn whitebox_all_16_amps_di_audit_distinct_gain_matched_and_safe() {
    assert_eq!(BUILTIN_AMP_COUNT, 16);
    let (di, is_real) = load_di(2.5);
    let mut rms_db_list = Vec::with_capacity(BUILTIN_AMP_COUNT);
    let mut hf_ratios = Vec::with_capacity(BUILTIN_AMP_COUNT);

    println!(
        "\n=== 16-Amp Whitebox DI Audit (source={}) ===",
        if is_real { "guitar-di-48k.wav" } else { "synthetic" }
    );
    println!("{:<4} {:<8} {:<8} {:>9} {:>9} {:>9} {:>7}", "IDX", "TOKEN", "CAT", "RMS dBFS", "PEAK dB", "DC", "HF_RAT");

    for idx in 0..BUILTIN_AMP_COUNT {
        let mut wb = WhiteboxEngine::zeroed();
        wb.set_sample_rate(48_000);
        let mut p = default_params_for_effect(effect_id_for_model(4, idx), 4);
        // Matched Gain=50, Master=50 for level-spread audit.
        p[0] = 50.0;
        p[1] = 50.0;

        let mut sq = 0.0f64;
        let mut sum = 0.0f64;
        let mut pk = 0.0f32;
        let mut hf_sq = 0.0f64;
        let mut prev_y = 0.0f32;
        let mut nan_inf = 0usize;

        for &x in &di {
            let y = wb.process_builtin_sample(idx, 0, x, &p);
            if !y.is_finite() {
                nan_inf += 1;
                continue;
            }
            sq += (y as f64) * (y as f64);
            sum += y as f64;
            pk = pk.max(y.abs());
            let d = (y - prev_y) as f64;
            hf_sq += d * d;
            prev_y = y;
        }
        let n = di.len().max(1) as f64;
        let rms = (sq / n).sqrt() as f32;
        let dc = (sum / n).abs() as f32;
        let rms_db = 20.0 * rms.max(1e-9).log10();
        let pk_db = 20.0 * pk.max(1e-9).log10();
        let hf_rat = ((hf_sq / n).sqrt() / (rms as f64).max(1e-9)) as f32;
        let meta = &BUILTIN_AMP_METAS[idx];
        let cat = amp_category_tag(idx);
        println!(
            "{:<4} {:<8} {:<8} {:>9.2} {:>9.2} {:>9.5} {:>7.3}",
            idx,
            meta.short_name,
            core::str::from_utf8(cat).unwrap_or("?"),
            rms_db,
            pk_db,
            dc,
            hf_rat
        );

        assert_eq!(nan_inf, 0, "amp #{idx} produced NaN/Inf");
        assert!(dc < 0.01, "amp #{idx} DC offset too high: {dc}");
        assert!(rms > 0.005, "amp #{idx} unexpectedly silent (rms={rms})");
        let _ = amp_category(idx);
        rms_db_list.push(rms_db);
        hf_ratios.push(hf_rat);
    }

    let mut sorted = rms_db_list.clone();
    sorted.sort_by(|a, b| a.partial_cmp(b).unwrap());
    let median = 0.5 * (sorted[7] + sorted[8]);
    let spread = sorted[15] - sorted[0];
    let hf_min = hf_ratios.iter().copied().fold(f32::INFINITY, f32::min);
    let hf_max = hf_ratios.iter().copied().fold(f32::NEG_INFINITY, f32::max);
    println!("Summary: median={median:.2} dBFS, spread={spread:.2} dB, hf_rat=[{hf_min:.3}..{hf_max:.3}]");

    // No wild >10 dB jump away from the 16-amp median at matched Gain=50, Master=50.
    for (i, &db) in rms_db_list.iter().enumerate() {
        assert!(
            (db - median).abs() <= 10.0,
            "amp #{i} ({db:.2} dBFS) deviates >10 dB from 16-amp median ({median:.2} dBFS)"
        );
    }
    // Distinct spectral/level responses across models.
    assert!(
        hf_max - hf_min > 0.04 && hf_max / hf_min.max(1.0e-4) > 1.8,
        "16 amps should exhibit distinct spectral tilt (hf_rat range {hf_min:.3}..{hf_max:.3})"
    );
    assert!(spread > 0.5, "16 amps should not be identical clones (spread={spread:.2} dB)");
}

fn run_pre_pitch(model: usize, params: &[f32], in_freq: f32, total_samples: usize, settle: usize) -> Vec<f32> {
    let mut dsp = DspEngine::new();
    dsp.set_sample_rate(48_000);
    for s in 0..12 {
        dsp.slots[s].effect_id = 0;
        dsp.slots[s].enabled = false;
    }
    let eid = effect_id_for_model(0, model);
    dsp.slots[0].effect_id = eid;
    dsp.slots[0].enabled = true;
    for (i, &v) in params.iter().enumerate().take(dsp.slots[0].params.len()) {
        dsp.slots[0].params[i] = v;
    }

    let mut out = Vec::with_capacity(total_samples.saturating_sub(settle));
    let mut l = [0.0f32; BLOCK];
    let mut r = [0.0f32; BLOCK];
    let mut n = 0usize;
    while n < total_samples {
        for i in 0..BLOCK {
            let ph = std::f32::consts::TAU * in_freq * ((n + i) as f32) / SR;
            let x = 0.25 * ph.sin();
            l[i] = x;
            r[i] = x;
        }
        dsp.process_stereo_block(&mut l, &mut r);
        for i in 0..BLOCK {
            let idx = n + i;
            assert!(l[i].is_finite() && r[i].is_finite(), "Pitch FX NaN/Inf at sample {idx}");
            if idx >= settle {
                out.push(l[i]);
            }
        }
        n += BLOCK;
    }
    out
}

#[test]
fn pitch_fx_shift_smart_harm_and_exp_sweep_verified() {
    // 1. Pitch Shift (PRE model 6): +12 st (220 -> ~440 Hz) and -12 st (220 -> ~110 Hz).
    let mut p_up = default_params_for_effect(effect_id_for_model(0, 6), 0);
    p_up[0] = 12.0;  // +12 st
    p_up[1] = 0.0;   // 0 cents detune
    p_up[2] = 100.0; // 100% wet
    let y_up = run_pre_pitch(6, &p_up, 220.0, 24_000, 8_192);
    let (f_up, _) = dominant_freq(&y_up, 100.0, 900.0, 2.0);
    assert!(
        (f_up - 440.0).abs() <= 440.0 * 0.05,
        "Pitch Shift +12 st expected ~440 Hz (±5%), got {f_up:.1} Hz"
    );

    let mut p_dn = p_up;
    p_dn[0] = -12.0; // -12 st
    let y_dn = run_pre_pitch(6, &p_dn, 220.0, 24_000, 8_192);
    let (f_dn, _) = dominant_freq(&y_dn, 60.0, 480.0, 1.5);
    assert!(
        (f_dn - 110.0).abs() <= 110.0 * 0.05,
        "Pitch Shift -12 st expected ~110 Hz (±5%), got {f_dn:.1} Hz"
    );

    // 2. Smart Harm (PRE model 7): C Major +3rd (interval_idx=5) on C4 -> E4 (~329.63 Hz) and D4 -> F4 (~349.23 Hz).
    let mut p_h = default_params_for_effect(effect_id_for_model(0, 7), 0);
    p_h[0] = 0.0;   // Key C
    p_h[1] = 0.0;   // Scale Major
    p_h[2] = 5.0;   // Interval +3rd (idx 5 in diatonic_harmony_semitones)
    p_h[3] = 100.0; // 100% wet harmony to measure shifted tone directly
    let y_c4 = run_pre_pitch(7, &p_h, 261.63, 32_000, 12_288);
    let m_e4 = goertzel_mag(&y_c4, 329.63);
    let m_eb4 = goertzel_mag(&y_c4, 311.13);
    assert!(
        m_e4 > m_eb4 * 2.0,
        "Smart Harm C Major +3rd on C4 should produce E4 (329.6 Hz), got E4={m_e4:.4} vs Eb4={m_eb4:.4}"
    );

    let y_d4 = run_pre_pitch(7, &p_h, 293.66, 32_000, 12_288);
    let m_f4 = goertzel_mag(&y_d4, 349.23);
    let m_fs4 = goertzel_mag(&y_d4, 369.99);
    assert!(
        m_f4 > m_fs4 * 2.0,
        "Smart Harm C Major +3rd on D4 should produce F4 (349.2 Hz), got F4={m_f4:.4} vs F#4={m_fs4:.4}"
    );

    // 3. EXP Pitch (PRE model 8): continuous 0% -> 100% sweep (0 -> +12 st), bounded step (no click/zipper).
    let mut dsp = DspEngine::new();
    dsp.set_sample_rate(48_000);
    for s in 0..12 {
        dsp.slots[s].effect_id = 0;
        dsp.slots[s].enabled = false;
    }
    let eid_exp = effect_id_for_model(0, 8);
    let mut p_exp = default_params_for_effect(eid_exp, 0);
    p_exp[0] = 0.0;   // Sweep 0%
    p_exp[1] = 0.0;   // Heel 0 st
    p_exp[2] = 12.0;  // Toe +12 st
    p_exp[4] = 100.0; // Mix 100%
    dsp.slots[0].effect_id = eid_exp;
    dsp.slots[0].enabled = true;
    for (i, &v) in p_exp.iter().enumerate().take(dsp.slots[0].params.len()) {
        dsp.slots[0].params[i] = v;
    }

    let total_blocks = 300usize;
    let mut l = [0.0f32; BLOCK];
    let mut r = [0.0f32; BLOCK];
    let mut prev = 0.0f32;
    let mut max_delta = 0.0f32;
    for b in 0..total_blocks {
        let pct = (b as f32 / (total_blocks - 1) as f32) * 100.0;
        dsp.slots[0].params[0] = pct;
        for i in 0..BLOCK {
            let ph = std::f32::consts::TAU * 220.0 * ((b * BLOCK + i) as f32) / SR;
            l[i] = 0.25 * ph.sin();
            r[i] = l[i];
        }
        dsp.process_stereo_block(&mut l, &mut r);
        for &y in &l {
            assert!(y.is_finite());
            max_delta = max_delta.max((y - prev).abs());
            prev = y;
        }
    }
    assert!(
        max_delta < 0.25,
        "EXP Pitch sweep produced click/zipper spike: max_delta={max_delta:.4}"
    );
}

#[test]
fn footswitch_mode_filter_hybrid_layouts_and_simplified_stomp_snapshots() {
    // 1. enabled_fs_modes = Stomp(bit1) | Preset(bit0) skips Scene(2), Hybrid(3), Setlist(4).
    let mask = 0b00011u8;
    assert_eq!(FootswitchCtrl::next_enabled_mode(0, mask), 1);
    assert_eq!(FootswitchCtrl::next_enabled_mode(1, mask), 0);
    assert_eq!(FootswitchCtrl::next_enabled_mode(2, mask), 0);
    assert_eq!(FootswitchCtrl::next_cycle_all_mode_filtered(1, false, mask), (0, false));
    assert_eq!(FootswitchCtrl::next_cycle_all_mode_filtered(0, false, mask), (0, true));
    assert_eq!(FootswitchCtrl::next_cycle_all_mode_filtered(0, true, mask), (1, false));
    // Empty mask safely falls back to Preset (0) so user is never trapped.
    assert_eq!(FootswitchCtrl::next_enabled_mode(0, 0), 0);
    assert_eq!(FootswitchCtrl::next_enabled_mode(1, 0), 0);

    // 2. Helper to test Tap A / Hold A / Tap B / Hold B for each Hybrid Layout.
    let run_gesture = |layout: u8, bit: u8, hold: bool| -> FsAction {
        let mut fc = FootswitchCtrl::new();
        let _ = fc.update_with_config(
            bit,
            100,
            FsContext::Normal,
            false,
            3,
            0,
            FS_AB_HOLD_DIRECT_LOOPER,
            DEFAULT_ENABLED_FS_MODES,
            layout,
        );
        if hold {
            fc.update_with_config(
                bit,
                100 + FS_HOLD_MS + 10,
                FsContext::Normal,
                false,
                3,
                0,
                FS_AB_HOLD_DIRECT_LOOPER,
                DEFAULT_ENABLED_FS_MODES,
                layout,
            )
        } else {
            fc.update_with_config(
                0,
                180,
                FsContext::Normal,
                false,
                3,
                0,
                FS_AB_HOLD_DIRECT_LOOPER,
                DEFAULT_ENABLED_FS_MODES,
                layout,
            )
        }
    };

    // Classic: Tap A=Preset+, Hold A=TapTempo, Tap B=Scene+, Hold B=CycleQuickMode
    assert_eq!(run_gesture(HYBRID_LAYOUT_CLASSIC, FS_BIT_A, false), FsAction::StepPreset(1));
    assert_eq!(run_gesture(HYBRID_LAYOUT_CLASSIC, FS_BIT_A, true), FsAction::TapTempoHit);
    assert_eq!(run_gesture(HYBRID_LAYOUT_CLASSIC, FS_BIT_B, false), FsAction::StepScene(1));
    assert!(matches!(run_gesture(HYBRID_LAYOUT_CLASSIC, FS_BIT_B, true), FsAction::CycleQuickMode(_)));

    // Preset-First: Tap A=Preset+, Hold A=Preset-, Tap B=HybridStompSceneToggle, Hold B=TapTempo
    assert_eq!(run_gesture(HYBRID_LAYOUT_PRESET_FIRST, FS_BIT_A, false), FsAction::StepPreset(1));
    assert_eq!(run_gesture(HYBRID_LAYOUT_PRESET_FIRST, FS_BIT_A, true), FsAction::StepPreset(-1));
    assert_eq!(run_gesture(HYBRID_LAYOUT_PRESET_FIRST, FS_BIT_B, false), FsAction::HybridStompSceneToggle);
    assert_eq!(run_gesture(HYBRID_LAYOUT_PRESET_FIRST, FS_BIT_B, true), FsAction::TapTempoHit);

    // Scene+Preset: Tap A=Scene-, Hold A=Preset-, Tap B=Scene+, Hold B=Preset+
    assert_eq!(run_gesture(HYBRID_LAYOUT_SCENE_PRESET, FS_BIT_A, false), FsAction::StepScene(3));
    assert_eq!(run_gesture(HYBRID_LAYOUT_SCENE_PRESET, FS_BIT_A, true), FsAction::StepPreset(-1));
    assert_eq!(run_gesture(HYBRID_LAYOUT_SCENE_PRESET, FS_BIT_B, false), FsAction::StepScene(1));
    assert_eq!(run_gesture(HYBRID_LAYOUT_SCENE_PRESET, FS_BIT_B, true), FsAction::StepPreset(1));

    // Direct Looper vs Cycle Modes on FS A+B Hold.
    let mut fc = FootswitchCtrl::new();
    let _ = fc.update_with_config(FS_BIT_A | FS_BIT_B, 100, FsContext::Normal, false, 1, 0, FS_AB_HOLD_DIRECT_LOOPER, mask, HYBRID_LAYOUT_CLASSIC);
    assert_eq!(
        fc.update_with_config(FS_BIT_A | FS_BIT_B, 750, FsContext::Normal, false, 1, 0, FS_AB_HOLD_DIRECT_LOOPER, mask, HYBRID_LAYOUT_CLASSIC),
        FsAction::ToggleLooperPage
    );
    let mut fc2 = FootswitchCtrl::new();
    let _ = fc2.update_with_config(FS_BIT_A | FS_BIT_B, 100, FsContext::Normal, false, 1, 0, FS_AB_HOLD_CYCLE_MODES, mask, HYBRID_LAYOUT_CLASSIC);
    assert_eq!(
        fc2.update_with_config(FS_BIT_A | FS_BIT_B, 750, FsContext::Normal, false, 1, 0, FS_AB_HOLD_CYCLE_MODES, mask, HYBRID_LAYOUT_CLASSIC),
        FsAction::CycleAllMode
    );

    // 3. Emulator snapshots render distinct valid 320x240 frames (Stomp->Edit returns full 2x6 Rig View).
    let expected_px = (LCD_WIDTH as usize) * (LCD_HEIGHT as usize);
    let stomp_edit = render_emulator_screen_for_test("simplified_stomp_inline");
    let stomp = render_emulator_screen_for_test("stomp");
    let simp = render_emulator_screen_for_test("simplified");
    let rig = render_emulator_screen_for_test("rig_view");
    assert_eq!(stomp_edit.len(), expected_px);
    assert_ne!(stomp_edit, stomp, "Stomp->Edit Home view must differ from StompGig");
    assert_ne!(stomp_edit, simp, "Stomp->Edit Home view must differ from Simplified Home");
    // 2x6 Rig View chain area (rows 30..150) must match full Rig View identically.
    let chain_start = 30 * (LCD_WIDTH as usize);
    let chain_end = 150 * (LCD_WIDTH as usize);
    assert_eq!(
        &stomp_edit[chain_start..chain_end],
        &rig[chain_start..chain_end],
        "Stomp->Edit in Simplified mode must render the full 2x6 Rig View chain"
    );
    for key in ["amp_categories", "pitch_shift", "smart_harm", "exp_pitch", "fs_settings"] {
        let fb = render_emulator_screen_for_test(key);
        assert_eq!(fb.len(), expected_px, "{key} frame size mismatch");
        assert!(fb.iter().any(|&px| px != 0), "{key} frame must be non-empty");
    }
}

#[test]
fn wire_compat_owbx_16_amps_global_90b_and_ble_packetizer() {
    // 1. OWBX 80-byte round-trip for all 16 amps (0..=15) + legacy v1 encoding for 0..=7.
    for id in 0..BUILTIN_AMP_COUNT as u8 {
        let mut spec = WhiteboxSpec::zeroed();
        spec.enabled = id % 2 == 0;
        spec.active_schematic_id = id;
        spec.topology = 1;
        spec.mix = 1.0;
        let mut buf = [0u8; OWBX_WIRE_LEN];
        spec.encode(&mut buf);
        if id < 8 {
            // Legacy v1 layout preserved: high bits in out[6] stay 0.
            assert_eq!(buf[6], u8::from(spec.enabled));
        }
        let dec = WhiteboxSpec::decode(&buf).expect("decode OWBX");
        assert_eq!(dec.enabled, spec.enabled);
        assert_eq!(dec.active_schematic_id, id);
    }

    // 2. GlobalSettings 91-byte round-trip + legacy 88/90-byte fallback.
    assert_eq!(GlobalSettings::WIRE_LEN, 91);
    let mut g = GlobalSettings::default();
    g.enabled_fs_modes = 0b10101;
    g.hybrid_layout = HYBRID_LAYOUT_SCENE_PRESET;
    g.adc_input_mode = opengp150_core::ADC_INPUT_MODE_RIGHT_20DB;
    let mut wire = [0u8; GlobalSettings::WIRE_LEN];
    g.encode(&mut wire);
    let dec = GlobalSettings::decode(&wire).expect("decode 91B GlobalSettings");
    assert_eq!(dec.enabled_fs_modes, 0b10101);
    assert_eq!(dec.hybrid_layout, HYBRID_LAYOUT_SCENE_PRESET);
    assert_eq!(dec.adc_input_mode, opengp150_core::ADC_INPUT_MODE_RIGHT_20DB);

    // Zero enabled mask sanitizes to >= 1 mode.
    wire[88] = 0;
    let dec_zero = GlobalSettings::decode(&wire).expect("decode zero mask");
    assert_ne!(dec_zero.enabled_fs_modes, 0);

    // Legacy 88-byte and 90-byte payloads fall back cleanly.
    let legacy = GlobalSettings::decode(&wire[..88]).expect("decode legacy 88B GlobalSettings");
    assert_ne!(legacy.enabled_fs_modes, 0);
    assert_eq!(legacy.hybrid_layout, HYBRID_LAYOUT_CLASSIC);
    assert_eq!(legacy.adc_input_mode, opengp150_core::ADC_INPUT_MODE_DUAL_AUTO);
    let legacy90 = GlobalSettings::decode(&wire[..90]).expect("decode legacy 90B GlobalSettings");
    assert_eq!(legacy90.adc_input_mode, opengp150_core::ADC_INPUT_MODE_DUAL_AUTO);

    // 3. BLE packetizer & chunk bounds (Windows 96 B / default 120 B).
    let chunk = ble_chunk_size();
    assert!((20..=512).contains(&chunk));
    let mut sysex = vec![0xF0u8, 0x7D, 0x01];
    sysex.extend((0..300u16).map(|i| (i & 0x7F) as u8));
    sysex.push(0xF7);
    for max_len in [96usize, 120usize, chunk] {
        let pkts = pack_ble_midi_packets(&sysex, max_len);
        assert!(!pkts.is_empty());
        for p in &pkts {
            assert!(p.len() <= max_len, "BLE pkt {} > max {max_len}", p.len());
            assert!((p[0] & 0x80) != 0, "BLE-MIDI header byte must have MSB set");
        }
    }
}

#[test]
fn selectable_adc_input_modes_and_compensation() {
    use opengp150_core::dsp::{DualAdcInput, FULL_SCALE_24_IN_32};
    use opengp150_core::{
        ADC_INPUT_MODE_DUAL_AUTO, ADC_INPUT_MODE_LEFT_0DB, ADC_INPUT_MODE_RIGHT_20DB,
    };

    let mut adc_l = DualAdcInput::new();
    let mut adc_r = DualAdcInput::new();
    let mut adc_a = DualAdcInput::new();

    // Feed quiet signal where Left=0.01*FS and Right=10.01*Left (+20 dB) so Dual Auto uses Right,
    // Left Only reads strictly Left (zero Right bleed), and Right Only divides by 10.01.
    let l_amp = 0.01f32 * FULL_SCALE_24_IN_32;
    let r_amp = 10.01f32 * l_amp;
    let mut peak_l = 0.0f32;
    let mut peak_r = 0.0f32;
    let mut peak_a = 0.0f32;
    for i in 0..512 {
        let s = (i as f32 * 0.08).sin();
        let raw_l = (s * l_amp) as i32;
        let raw_r = (s * r_amp) as i32;
        peak_l = peak_l.max(adc_l.process_sample_mode(raw_l, raw_r, ADC_INPUT_MODE_LEFT_0DB).abs());
        peak_r = peak_r.max(adc_r.process_sample_mode(raw_l, raw_r, ADC_INPUT_MODE_RIGHT_20DB).abs());
        peak_a = peak_a.max(adc_a.process_sample_mode(raw_l, raw_r, ADC_INPUT_MODE_DUAL_AUTO).abs());
    }
    assert!((peak_l - 0.01).abs() < 0.002, "Left 0dB peak={peak_l}");
    assert!((peak_r - 0.01).abs() < 0.002, "Right +20dB compensated peak={peak_r}");
    assert!((peak_a - 0.01).abs() < 0.002, "Dual Auto peak={peak_a}");

    // Verify Left Only completely ignores Right channel (even if Right is huge), and Right Only ignores Left.
    let mut adc_iso_l = DualAdcInput::new();
    let mut adc_iso_r = DualAdcInput::new();
    let out_l = adc_iso_l.process_sample_mode(0, 1_000_000_000, ADC_INPUT_MODE_LEFT_0DB);
    let out_r = adc_iso_r.process_sample_mode(500_000_000, 0, ADC_INPUT_MODE_RIGHT_20DB);
    assert_eq!(out_l, 0.0);
    assert_eq!(out_r, 0.0);

    // Block processor matches mode switching with finite output & zero DC jump.
    let mut rx = [0i32; 64 * 6];
    let mut out = [0.0f32; 64];
    for i in 0..64 {
        let s = ((i as f32) * 0.1).sin();
        rx[i * 6] = (s * 0.05 * FULL_SCALE_24_IN_32) as i32;
        rx[i * 6 + 3] = (s * 0.50 * FULL_SCALE_24_IN_32) as i32;
    }
    for mode in [ADC_INPUT_MODE_DUAL_AUTO, ADC_INPUT_MODE_LEFT_0DB, ADC_INPUT_MODE_RIGHT_20DB] {
        adc_a.process_block_sai6_mode(&rx, &mut out, mode);
        assert!(out.iter().all(|v| v.is_finite()));
    }
}

#[test]
fn usb_fx_loop_send_return_gains_meters_clip_and_telemetry() {
    use opengp150_core::dsp::UsbFxLoopBlock;
    use opengp150_core::{
        CAT_USB_FX_LOOP, CustomTelemetry, USB_FX_LEVEL_MAX_DB, USB_FX_LEVEL_MIN_DB,
        USB_FX_RETURN_PARAM_IDX, USB_FX_SEND_PARAM_IDX, default_params_for_effect,
        effect_id_for_model, effect_param_descs, fw_node::FwNode,
    };

    // 1. Parameter metadata & defaults (0.0 dB default, -30..+12 dB range).
    let eid = effect_id_for_model(CAT_USB_FX_LOOP, 0);
    let descs = effect_param_descs(eid, 8);
    assert_eq!(descs.len(), 2);
    assert_eq!(descs[0].min, USB_FX_LEVEL_MIN_DB);
    assert_eq!(descs[0].max, USB_FX_LEVEL_MAX_DB);
    assert_eq!(descs[0].default, 0.0);
    assert_eq!(descs[1].default, 0.0);
    let defs = default_params_for_effect(eid, 8);
    assert_eq!(defs[USB_FX_SEND_PARAM_IDX], 0.0);
    assert_eq!(defs[USB_FX_RETURN_PARAM_IDX], 0.0);

    // 2. Per-block Send (+12 dB) & Return (-30 dB) gain scaling, independent meters & CLIP latches.
    let mut node = FwNode::new();
    node.dsp.order = [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11];
    node.dsp.global_bypass = false;
    for i in 0..12 {
        node.set_slot_power(i, false);
    }
    node.set_slot_effect_id(8, eid);
    node.set_slot_power(8, true);
    node.set_slot_param(8, USB_FX_SEND_PARAM_IDX, 12.0); // ~3.981x -> clips on 0.3 input!
    node.set_slot_param(8, USB_FX_RETURN_PARAM_IDX, -30.0); // ~0.0316x -> quiet return, no clip

    let mut send_buf = [[0.0f32; 64]; 2];
    let ret_buf = [[0.5f32; 64]; 2];
    let mut l = [0.3f32; 64];
    let mut r = [0.3f32; 64];
    for _ in 0..12 {
        l.fill(0.3);
        r.fill(0.3);
        let mut blk = UsbFxLoopBlock::new(&mut send_buf, Some(&ret_buf));
        node.dsp.process_stereo_block_with_usb_loop(&mut l, &mut r, Some(&mut blk));
        assert!(blk.visited());
    }
    let send_pk_last = send_buf[0].iter().fold(0.0f32, |m, &v| m.max(v.abs()));
    let ret_pk_last = l.iter().fold(0.0f32, |m, &v| m.max(v.abs()));
    assert!((send_pk_last - 0.3 * 3.981).abs() < 0.08, "send_pk={send_pk_last}");
    assert!((ret_pk_last - 0.5 * 0.03162).abs() < 0.02, "ret_pk={ret_pk_last}");
    assert!(node.dsp.usb_loop_send_clip(), "Send should latch CLIP");
    assert!(!node.dsp.usb_loop_return_clip(), "Return must NOT latch CLIP");

    // 3. Per-preset save/load persists Send & Return levels.
    node.active_slot = 3;
    node.set_slot_param(8, USB_FX_SEND_PARAM_IDX, -6.5);
    node.set_slot_param(8, USB_FX_RETURN_PARAM_IDX, 4.5);
    node.save_active_to_bank();
    node.set_slot_param(8, USB_FX_SEND_PARAM_IDX, 0.0);
    node.set_slot_param(8, USB_FX_RETURN_PARAM_IDX, 0.0);
    node.switch_preset(3);
    assert!((node.dsp.slots[8].params[USB_FX_SEND_PARAM_IDX] - (-6.5)).abs() < 0.05);
    assert!((node.dsp.slots[8].params[USB_FX_RETURN_PARAM_IDX] - 4.5).abs() < 0.05);

    // 4. CustomTelemetry 44 B round-trip + legacy 40 B decode.
    assert_eq!(CustomTelemetry::WIRE_LEN, 44);
    let mut tel = node.telemetry();
    tel.usb_loop_send_peak = 0.96;
    tel.usb_loop_return_peak = 0.35;
    tel.usb_loop_send_clip = true;
    tel.usb_loop_return_clip = false;
    let mut wire = [0u8; CustomTelemetry::WIRE_LEN];
    tel.encode(&mut wire);
    let dec = CustomTelemetry::decode(&wire).expect("decode 44B telemetry");
    assert!(dec.scene_valid);
    assert!(dec.usb_loop_send_clip);
    assert!(!dec.usb_loop_return_clip);
    assert!((dec.usb_loop_send_peak - 0.96).abs() < 0.005);
    assert!((dec.usb_loop_return_peak - 0.35).abs() < 0.005);
    let leg = CustomTelemetry::decode(&wire[..40]).expect("decode legacy 40B telemetry");
    assert_eq!(leg.usb_loop_send_peak, 0.0);
    assert_eq!(leg.usb_loop_return_peak, 0.0);
    assert!(!leg.usb_loop_send_clip);
    assert!(!leg.usb_loop_return_clip);
}
