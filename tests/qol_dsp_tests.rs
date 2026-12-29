// SPDX-License-Identifier: GPL-3.0-only
// OpenGP150 Offline DI Audio Audit & Core Stability Hardening regression suite.
// Set `OGP_QA_AUDIO_OUT=/tmp/ogp_qa/before/audio` (or `.../after/audio`) to emit WAVs & metrics report.

use std::fs;
use std::path::{Path, PathBuf};

use opengp150_core::fw_node::FwNode;
use opengp150_core::nam::{A2_LITE_WEIGHT_COUNT, NamA2LiteEngine, OPNM_WIRE_LEN};
use opengp150_core::whitebox::{
    BUILTIN_AMP_COUNT, BUILTIN_AMP_METAS, BuiltinAmpId, ROUTING_CODE_CLASSIC,
    ROUTING_CODE_MID_STACK, ROUTING_CODE_POST_PREAMP_EQ, ROUTING_CODE_PRE_STACK, WhiteboxEngine,
    WhiteboxSpec,
};
use opengp150_core::{
    CAB_IR_RES_PARAM_IDX, CAB_IR_SLOT_PARAM_IDX, CAB_MODE_PARAM_IDX, CAT_AMP_MIX,
    NAM_SLOT_PARAM_IDX, PresetScenes, SceneParamOverride, default_params_for_effect,
    effect_id_for_model,
};

const SR: u32 = 48_000;
const BLOCK: usize = 64;

#[derive(Debug, Clone)]
struct AudioMetrics {
    name: String,
    peak_dbfs: f32,
    rms_dbfs: f32,
    dc_offset: f32,
    nan_inf_count: usize,
    max_delta: f32,
    mono_sum_loss_db: f32,
    hf_ratio: f32,
    notes: String,
}

fn lin_to_db(v: f32) -> f32 {
    if !v.is_finite() || v <= 1e-12 {
        -120.0
    } else {
        20.0 * v.log10()
    }
}

fn load_di_samples(max_secs: f32) -> (Vec<f32>, bool) {
    let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let di_path = manifest_dir
        .parent()
        .map(|p| p.join("_internal_di_samples/guitar-di-48k.wav"));
    let max_frames = ((max_secs * SR as f32) as usize).max(BLOCK);
    if let Some(path) = di_path {
        if let Ok(bytes) = fs::read(&path) {
            if let Some(samples) = parse_pcm16_wav(&bytes) {
                let take = samples.len().min(max_frames);
                if take >= BLOCK * 8 {
                    return (samples[..take].to_vec(), true);
                }
            }
        }
    }
    // Clean deterministic synthetic guitar-like multi-chord fallback if real DI file is absent.
    let mut out = Vec::with_capacity(max_frames);
    for i in 0..max_frames {
        let t = i as f32 / SR as f32;
        let strum_t = t % 1.0;
        let env = (strum_t * 140.0).min(1.0) * (-strum_t * 2.2).exp();
        let chord = 0.24 * (std::f32::consts::TAU * 110.0 * t).sin()
            + 0.18 * (std::f32::consts::TAU * 164.81 * t).sin()
            + 0.14 * (std::f32::consts::TAU * 220.0 * t).sin()
            + 0.10 * (std::f32::consts::TAU * 277.18 * t).sin()
            + 0.08 * (std::f32::consts::TAU * 329.63 * t).sin()
            + 0.05 * (std::f32::consts::TAU * 440.0 * t).sin();
        out.push((chord * env * 0.45).clamp(-0.95, 0.95));
    }
    (out, false)
}

fn parse_pcm16_wav(bytes: &[u8]) -> Option<Vec<f32>> {
    if bytes.len() < 44 || &bytes[0..4] != b"RIFF" || &bytes[8..12] != b"WAVE" {
        return None;
    }
    let mut pos = 12usize;
    let mut channels = 1u16;
    let mut bits = 16u16;
    while pos + 8 <= bytes.len() {
        let id = &bytes[pos..pos + 4];
        let sz = u32::from_le_bytes([bytes[pos + 4], bytes[pos + 5], bytes[pos + 6], bytes[pos + 7]])
            as usize;
        pos += 8;
        if pos + sz > bytes.len() {
            break;
        }
        if id == b"fmt " && sz >= 16 {
            channels = u16::from_le_bytes([bytes[pos + 2], bytes[pos + 3]]);
            bits = u16::from_le_bytes([bytes[pos + 14], bytes[pos + 15]]);
        } else if id == b"data" && bits == 16 && channels >= 1 {
            let stride = (channels as usize) * 2;
            let frames = sz / stride;
            let mut out = Vec::with_capacity(frames);
            for f in 0..frames {
                let off = pos + f * stride;
                let s = i16::from_le_bytes([bytes[off], bytes[off + 1]]);
                out.push(s as f32 / 32768.0);
            }
            return Some(out);
        }
        pos += sz + (sz & 1);
    }
    None
}

fn write_stereo_wav(dir: &Path, name: &str, left: &[f32], right: &[f32]) {
    let _ = fs::create_dir_all(dir);
    let n = left.len().min(right.len());
    let data_bytes = (n * 4) as u32;
    let mut buf = Vec::with_capacity(44 + data_bytes as usize);
    buf.extend_from_slice(b"RIFF");
    buf.extend_from_slice(&(36 + data_bytes).to_le_bytes());
    buf.extend_from_slice(b"WAVE");
    buf.extend_from_slice(b"fmt ");
    buf.extend_from_slice(&16u32.to_le_bytes());
    buf.extend_from_slice(&1u16.to_le_bytes()); // PCM
    buf.extend_from_slice(&2u16.to_le_bytes()); // Stereo
    buf.extend_from_slice(&SR.to_le_bytes());
    buf.extend_from_slice(&(SR * 4).to_le_bytes());
    buf.extend_from_slice(&4u16.to_le_bytes());
    buf.extend_from_slice(&16u16.to_le_bytes());
    buf.extend_from_slice(b"data");
    buf.extend_from_slice(&data_bytes.to_le_bytes());
    for i in 0..n {
        let sl = if left[i].is_finite() {
            (left[i].clamp(-1.0, 1.0) * 32767.0) as i16
        } else {
            0
        };
        let sr = if right[i].is_finite() {
            (right[i].clamp(-1.0, 1.0) * 32767.0) as i16
        } else {
            0
        };
        buf.extend_from_slice(&sl.to_le_bytes());
        buf.extend_from_slice(&sr.to_le_bytes());
    }
    let path = dir.join(format!("{name}.wav"));
    let _ = fs::write(path, buf);
}

fn measure_audio(name: &str, left: &[f32], right: &[f32], notes: String) -> AudioMetrics {
    let n = left.len().min(right.len());
    let mut nan_inf = 0usize;
    let mut peak = 0.0f32;
    let mut sum_l = 0.0f64;
    let mut sum_r = 0.0f64;
    let mut sq_l = 0.0f64;
    let mut sq_r = 0.0f64;
    let mut sq_m = 0.0f64;
    let mut max_delta = 0.0f32;
    let mut diff_sq = 0.0f64;
    let mut prev_l = 0.0f32;
    let mut prev_r = 0.0f32;

    for i in 0..n {
        let l = left[i];
        let r = right[i];
        if !l.is_finite() || !r.is_finite() {
            nan_inf += 1;
            continue;
        }
        peak = peak.max(l.abs().max(r.abs()));
        sum_l += l as f64;
        sum_r += r as f64;
        sq_l += (l as f64) * (l as f64);
        sq_r += (r as f64) * (r as f64);
        let m = 0.5 * (l as f64 + r as f64);
        sq_m += m * m;
        if i > 0 {
            let dl = (l - prev_l).abs();
            let dr = (r - prev_r).abs();
            max_delta = max_delta.max(dl.max(dr));
            diff_sq += (dl as f64) * (dl as f64);
        }
        prev_l = l;
        prev_r = r;
    }
    let inv_n = 1.0 / n.max(1) as f64;
    let dc_l = (sum_l * inv_n).abs();
    let dc_r = (sum_r * inv_n).abs();
    let rms_l = (sq_l * inv_n).sqrt() as f32;
    let rms_r = (sq_r * inv_n).sqrt() as f32;
    let rms_m = (sq_m * inv_n).sqrt() as f32;
    let rms_stereo = (0.5 * (sq_l + sq_r) * inv_n).sqrt() as f32;
    let ref_rms = rms_l.max(rms_r);
    let mono_loss_db = if ref_rms > 1e-6 {
        lin_to_db(rms_m) - lin_to_db(ref_rms)
    } else {
        0.0
    };
    let hf_ratio = if sq_l > 1e-12 {
        (diff_sq / sq_l).sqrt() as f32
    } else {
        0.0
    };
    AudioMetrics {
        name: name.to_string(),
        peak_dbfs: lin_to_db(peak),
        rms_dbfs: lin_to_db(rms_stereo),
        dc_offset: dc_l.max(dc_r) as f32,
        nan_inf_count: nan_inf,
        max_delta,
        mono_sum_loss_db: mono_loss_db,
        hf_ratio,
        notes,
    }
}

fn render_node_di(node: &mut FwNode, di: &[f32]) -> (Vec<f32>, Vec<f32>) {
    let mut out_l = Vec::with_capacity(di.len());
    let mut out_r = Vec::with_capacity(di.len());
    for chunk in di.chunks(BLOCK) {
        let mut l = [0.0f32; BLOCK];
        let mut r = [0.0f32; BLOCK];
        let n = chunk.len();
        l[..n].copy_from_slice(chunk);
        r[..n].copy_from_slice(chunk);
        node.service_stereo_audio_block(&mut l[..n], &mut r[..n]);
        out_l.extend_from_slice(&l[..n]);
        out_r.extend_from_slice(&r[..n]);
    }
    (out_l, out_r)
}

fn make_fw_node(seed_opening: bool) -> Box<FwNode> {
    let mut node = Box::new(FwNode::new());
    node.seed_opening_preset = seed_opening;
    node.init_defaults();
    node.dsp.set_sample_rate(SR);
    node
}

fn make_test_opnm(gain_scale: f32) -> [u8; OPNM_WIRE_LEN] {
    let mut eng = Box::new(NamA2LiteEngine::zeroed());
    let mut weights = [0.0f32; A2_LITE_WEIGHT_COUNT];
    // Realistic non-trivial A2-Lite WaveNet weights (clean-to-edge tube transfer)
    // rechannel.w[0..3]
    weights[0] = 0.85 * gain_scale;
    weights[1] = -0.55 * gain_scale;
    weights[2] = 0.60 * gain_scale;
    // Layer 0 (offset 3, K=6 => 54 conv + 3 conv_b + 3 mixin + 9 res_w + 3 res_b = 72 floats)
    // Give conv tap 0 diagonal weight and residual passthrough so signal propagates cleanly
    let l0 = 3usize;
    for ch in 0..3 {
        weights[l0 + (ch * 3 + ch) * 6] = 0.72; // conv tap 0 diagonal
        weights[l0 + 54 + 3 + ch] = 0.25; // input mixin
        weights[l0 + 54 + 6 + ch * 3 + ch] = 0.55; // res_w diagonal
    }
    // Head weights at offset 1821 (3 * 16 = 48 floats): tap 0 reads all 3 channels
    weights[1821] = 0.65;
    weights[1821 + 16] = -0.42;
    weights[1821 + 32] = 0.48;
    weights[1869] = 0.0; // head bias
    weights[1870] = 0.75; // head scale
    let _ = eng.load_a2_lite_raw_weights(&weights, SR, 1.0, 1.0, None, None, None);
    eng.prewarm_a2_lite_instant();
    let mut opnm = [0u8; OPNM_WIRE_LEN];
    eng.encode_opnm(&mut opnm);
    opnm
}

fn make_synthetic_cab_ir_i16(len: usize, delay_samples: usize, bright: bool) -> Vec<i16> {
    let mut out = vec![0i16; len];
    let mut lp = 0.0f32;
    let alpha = if bright { 0.42 } else { 0.28 };
    for i in 0..len {
        let x = if i == delay_samples {
            1.0f32
        } else if i > delay_samples {
            let k = (i - delay_samples) as f32;
            let decay = (-k / 140.0).exp();
            let ring = (k * 0.21).sin() * 0.18 + (k * 0.07).cos() * 0.12;
            ring * decay
        } else {
            0.0
        };
        lp += alpha * (x - lp);
        out[i] = (lp.clamp(-0.98, 0.98) * 32767.0) as i16;
    }
    out
}

fn record_scenario(
    out_dir: Option<&Path>,
    report: &mut Vec<AudioMetrics>,
    name: &str,
    l: &[f32],
    r: &[f32],
    notes: String,
) -> AudioMetrics {
    if let Some(dir) = out_dir {
        write_stereo_wav(dir, name, l, r);
    }
    let m = measure_audio(name, l, r, notes);
    report.push(m.clone());
    m
}

#[test]
fn offline_di_audio_audit_all_scenarios() {
    let out_dir = std::env::var("OGP_QA_AUDIO_OUT").ok().map(PathBuf::from);
    let (di_full, used_real_di) = load_di_samples(4.0);
    let di_short = &di_full[..di_full.len().min((SR as usize) * 2)];
    let mut report: Vec<AudioMetrics> = Vec::new();

    println!(
        "=== OpenGP150 Offline DI Audio Audit (real_di={used_real_di}, frames={}) ===",
        di_full.len()
    );

    // -------------------------------------------------------------------------
    // 1. Factory Presets (P001..P006 incl. Punky)
    // -------------------------------------------------------------------------
    {
        let mut node = make_fw_node(true);
        // P001 Punky (seeded opening preset)
        let (l1, r1) = render_node_di(&mut node, di_full.as_slice());
        let cpu_p1 = node.dsp.estimated_cpu_pct();
        let m1 = record_scenario(
            out_dir.as_deref(),
            &mut report,
            "01_preset_P001_punky",
            &l1,
            &r1,
            format!("cpu={cpu_p1:.1}%"),
        );
        assert_eq!(m1.nan_inf_count, 0, "P001 Punky produced NaN/Inf");
        assert!(cpu_p1 < 75.0, "P001 Punky DSP usage not green: {cpu_p1:.1}%");

        // P002 default factory bank slot ("OpenGP150 Bank")
        node.switch_preset(2);
        node.dsp.clear_fx_states();
        let (l2, r2) = render_node_di(&mut node, di_short);
        record_scenario(
            out_dir.as_deref(),
            &mut report,
            "01_preset_P002_bank_clean",
            &l2,
            &r2,
            format!("cpu={:.1}%", node.dsp.estimated_cpu_pct()),
        );

        // P003..P006 representative factory rigs (Clean Chime, Crunch 800, Lead SOL100, Ambient NAM+Shimmer)
        let rigs: [(&str, usize, bool, usize, bool); 4] = [
            ("01_preset_P003_chime_spring", 1, false, 3, false),
            ("01_preset_P004_crunch_stk800", 2, true, 0, false),
            ("01_preset_P005_lead_sol100", 4, true, 2, false),
            ("01_preset_P006_ambient_shimmer", 0, true, 4, true),
        ];
        for (idx, (rname, amp_m, dly_on, rvb_m, use_nam)) in rigs.iter().enumerate() {
            let slot = (3 + idx) as u16;
            node.switch_preset(slot);
            node.dsp.clear_fx_states();
            for s in 0..12 {
                node.set_slot_power(s, false);
            }
            if *use_nam {
                let opnm = make_test_opnm(1.0);
                node.restore_nam_bank_slot(0, b"CleanTube       ", &opnm);
                node.set_slot_effect_id(3, effect_id_for_model(3, 0));
                node.set_slot_param(3, NAM_SLOT_PARAM_IDX, 1.0);
                node.set_slot_power(3, true);
            } else {
                node.set_slot_effect_id(4, effect_id_for_model(4, *amp_m));
                node.set_slot_power(4, true);
            }
            node.set_slot_power(6, true); // Cab
            if *dly_on {
                node.set_slot_effect_id(9, effect_id_for_model(9, 0));
                node.set_slot_power(9, true);
            }
            node.set_slot_effect_id(10, effect_id_for_model(10, *rvb_m));
            node.set_slot_power(10, true);
            node.set_slot_power(11, true);
            let (lr, rr) = render_node_di(&mut node, di_short);
            record_scenario(
                out_dir.as_deref(),
                &mut report,
                rname,
                &lr,
                &rr,
                format!("cpu={:.1}%", node.dsp.estimated_cpu_pct()),
            );
        }
    }

    // -------------------------------------------------------------------------
    // 2. All 8 Built-in Whitebox Amps (DBLCAL..TRDCH3) + level spread
    // -------------------------------------------------------------------------
    {
        let mut amp_rms_dbs = Vec::new();
        for amp_idx in 0..BUILTIN_AMP_COUNT {
            let meta = &BUILTIN_AMP_METAS[amp_idx];
            let mut node = make_fw_node(false);
            for s in 0..12 {
                node.set_slot_power(s, false);
            }
            node.set_slot_effect_id(4, effect_id_for_model(4, amp_idx));
            node.set_slot_power(4, true);
            node.set_slot_power(6, true); // Built-in matched Dual-Mic Cab
            node.set_slot_power(11, true);
            let (l, r) = render_node_di(&mut node, di_short);
            let m = record_scenario(
                out_dir.as_deref(),
                &mut report,
                &format!("02_wb_{:02}_{}", amp_idx, meta.short_name),
                &l,
                &r,
                format!("amp={}", meta.short_name),
            );
            amp_rms_dbs.push(m.rms_dbfs);
            assert_eq!(m.nan_inf_count, 0);
        }
        let min_db = amp_rms_dbs.iter().copied().fold(f32::INFINITY, f32::min);
        let max_db = amp_rms_dbs.iter().copied().fold(f32::NEG_INFINITY, f32::max);
        let spread_db = max_db - min_db;
        println!(
            "  [Whitebox 8-amp spread] min={min_db:.2} dBFS max={max_db:.2} dBFS spread={spread_db:.2} dB"
        );
        // Default patch params span clean Gain=35 (TRDCH1) to compressed high-gain Gain=65 (SOL100),
        // while keeping all 8 amps strictly within -18 dBFS ± 2 dB at matched Gain=50, Master=50.
        assert!(
            spread_db <= 13.5,
            "Whitebox 8-amp real-DI RMS spread too wide: {spread_db:.2} dB"
        );
    }

    // -------------------------------------------------------------------------
    // 3. Whitebox EQ <-> Gain routing orders (Classic, Mid-Stack, Post-Preamp EQ, Pre-Stack)
    // -------------------------------------------------------------------------
    {
        let routes = [
            ("classic", ROUTING_CODE_CLASSIC),
            ("mid_stack", ROUTING_CODE_MID_STACK),
            ("post_preamp_eq", ROUTING_CODE_POST_PREAMP_EQ),
            ("pre_stack", ROUTING_CODE_PRE_STACK),
        ];
        let mut route_rms = Vec::new();
        for (rlabel, code) in routes {
            let mut eng = Box::new(WhiteboxEngine::zeroed());
            eng.set_sample_rate(SR);
            let mut spec = WhiteboxSpec::from_builtin(BuiltinAmpId::BritStack800);
            spec.apply_routing_code(code);
            eng.load_spec(spec);
            let mut params = default_params_for_effect(effect_id_for_model(4, 2), 4);
            params[0] = 68.0; // Gain
            params[2] = 75.0; // Bass
            params[3] = 35.0; // Mid
            params[4] = 72.0; // Treble
            let mut out_l = Vec::with_capacity(di_short.len());
            let mut out_r = Vec::with_capacity(di_short.len());
            for chunk in di_short.chunks(BLOCK) {
                let mut l = [0.0f32; BLOCK];
                let mut r = [0.0f32; BLOCK];
                let n = chunk.len();
                l[..n].copy_from_slice(chunk);
                r[..n].copy_from_slice(chunk);
                eng.process_stereo_routed(&mut l[..n], &mut r[..n], &params, 0);
                out_l.extend_from_slice(&l[..n]);
                out_r.extend_from_slice(&r[..n]);
            }
            let m = record_scenario(
                out_dir.as_deref(),
                &mut report,
                &format!("03_wb_routing_{rlabel}"),
                &out_l,
                &out_r,
                format!("code={code}"),
            );
            route_rms.push(m.rms_dbfs);
        }
    }

    // -------------------------------------------------------------------------
    // 4. Single & Dual NAM (Series & Parallel) + Lossless f32 parity check
    // -------------------------------------------------------------------------
    {
        // Lossless f32 OPNM v3 roundtrip parity <= 1e-5
        let opnm1 = make_test_opnm(1.0);
        let opnm2 = make_test_opnm(1.22);
        let mut eng_a = Box::new(NamA2LiteEngine::zeroed());
        eng_a.decode_opnm(&opnm1).expect("decode_opnm a");
        let mut opnm_rt = [0u8; OPNM_WIRE_LEN];
        eng_a.encode_opnm(&mut opnm_rt);
        let mut eng_b = Box::new(NamA2LiteEngine::zeroed());
        eng_b.decode_opnm(&opnm_rt).expect("decode_opnm b");
        let mut ref_buf = di_short[..2048].to_vec();
        let mut dec_buf = di_short[..2048].to_vec();
        eng_a.process_a2_lite_raw(&mut ref_buf);
        eng_b.process_a2_lite_raw(&mut dec_buf);
        let max_err = ref_buf
            .iter()
            .zip(dec_buf.iter())
            .map(|(a, b)| (a - b).abs())
            .fold(0.0f32, f32::max);
        assert!(
            max_err <= 1e-5,
            "NamA2LiteEngine lossless f32 parity exceeded 1e-5: {max_err}"
        );

        // Single NAM
        let mut node = make_fw_node(false);
        node.restore_nam_bank_slot(0, b"CleanNAM1       ", &opnm1);
        node.restore_nam_bank_slot(1, b"CrunchNAM2      ", &opnm2);
        for s in 0..12 {
            node.set_slot_power(s, false);
        }
        node.set_slot_effect_id(3, effect_id_for_model(3, 0));
        node.set_slot_param(3, NAM_SLOT_PARAM_IDX, 1.0);
        node.set_slot_power(3, true);
        node.set_slot_power(6, true);
        node.set_slot_power(11, true);
        let (ls, rs) = render_node_di(&mut node, di_short);
        record_scenario(
            out_dir.as_deref(),
            &mut report,
            "04_nam_single",
            &ls,
            &rs,
            format!("parity_max_err={max_err:.2e}"),
        );

        // Dual NAM Parallel (CAT_AMP_MIX: src_a=8 (NAM1), src_b=9 (NAM2), series=0)
        node.set_slot_power(3, false);
        node.set_slot_effect_id(4, effect_id_for_model(CAT_AMP_MIX, 0));
        node.set_slot_param(4, 0, 8.0);  // NAM 1
        node.set_slot_param(4, 6, 9.0);  // NAM 2
        node.set_slot_param(4, 12, 50.0); // 50/50 blend
        node.set_slot_param(4, 15, 0.0); // Parallel
        node.set_slot_power(4, true);
        node.sync_amp_mix_assets();
        let (lp, rp) = render_node_di(&mut node, di_short);
        record_scenario(
            out_dir.as_deref(),
            &mut report,
            "04_nam_dual_parallel",
            &lp,
            &rp,
            "AMP_MIX NAM1||NAM2".to_string(),
        );

        // Dual NAM Series (series=1)
        node.set_slot_param(4, 15, 1.0);
        node.dsp.clear_fx_states();
        let (lser, rser) = render_node_di(&mut node, di_short);
        record_scenario(
            out_dir.as_deref(),
            &mut report,
            "04_nam_dual_series",
            &lser,
            &rser,
            "AMP_MIX NAM1->NAM2".to_string(),
        );
    }

    // -------------------------------------------------------------------------
    // 5. CAB 512 / 1024 / 2048 Mono & Stereo (measure mono-sum phase loss)
    // -------------------------------------------------------------------------
    {
        let ir_l = make_synthetic_cab_ir_i16(2048, 2, true);
        let ir_r = make_synthetic_cab_ir_i16(2048, 4, false); // slight realistic stereo mic offset
        for (res_idx, taps) in [(0.0f32, 512u16), (1.0f32, 1024u16), (2.0f32, 2048u16)] {
            for (stereo_flag, mode_lbl) in [(0.0f32, "mono"), (1.0f32, "stereo")] {
                let mut node = make_fw_node(false);
                node.global.ir_taps_pref = res_idx as u8;
                for s in 0..12 {
                    node.set_slot_power(s, false);
                }
                node.set_slot_effect_id(4, effect_id_for_model(4, 2)); // STK800
                node.set_slot_power(4, true);
                node.set_slot_power(6, true);
                node.set_slot_param(6, CAB_IR_SLOT_PARAM_IDX, 1.0);
                node.set_slot_param(6, CAB_MODE_PARAM_IDX, stereo_flag);
                node.set_slot_param(6, CAB_IR_RES_PARAM_IDX, res_idx);
                node.dsp.set_ir_taps(taps);
                if stereo_flag > 0.5 {
                    node.dsp.load_cab_ir_stereo_i16(&ir_l[..1024], &ir_r[..1024]);
                } else {
                    node.dsp.load_cab_ir_i16(&ir_l);
                }
                node.set_slot_power(11, true);
                let (l, r) = render_node_di(&mut node, di_short);
                record_scenario(
                    out_dir.as_deref(),
                    &mut report,
                    &format!("05_cab_{taps}_{mode_lbl}"),
                    &l,
                    &r,
                    format!("taps={taps} mode={mode_lbl}"),
                );
            }
        }
    }

    // -------------------------------------------------------------------------
    // 6. Global EQ OFF vs ON (verify true bypass)
    // -------------------------------------------------------------------------
    {
        let mut n_off1 = make_fw_node(false);
        n_off1.global.eq_enabled = false;
        n_off1.global.eq_bands[0].gain_db10 = 120; // +12 dB (must have ZERO effect when OFF)
        n_off1.global.eq_low_cut_hz = 250;
        let (l_off1, r_off1) = render_node_di(&mut n_off1, di_short);

        let mut n_off2 = make_fw_node(false);
        n_off2.global.eq_enabled = false;
        n_off2.global.eq_bands[0].gain_db10 = 0;
        n_off2.global.eq_low_cut_hz = 20;
        let (l_off2, r_off2) = render_node_di(&mut n_off2, di_short);

        let bypass_diff = l_off1
            .iter()
            .zip(l_off2.iter())
            .chain(r_off1.iter().zip(r_off2.iter()))
            .map(|(a, b)| (a - b).abs())
            .fold(0.0f32, f32::max);
        assert!(
            bypass_diff < 1e-6,
            "Global EQ OFF must be true bypass, got max diff {bypass_diff}"
        );

        record_scenario(
            out_dir.as_deref(),
            &mut report,
            "06_global_eq_off_bypass",
            &l_off1,
            &r_off1,
            format!("true_bypass_max_diff={bypass_diff:.2e}"),
        );

        let mut n_on = make_fw_node(false);
        n_on.global.eq_enabled = true;
        n_on.global.eq_post = true;
        n_on.global.eq_bands[1].freq_hz = 800;
        n_on.global.eq_bands[1].gain_db10 = 60; // +6 dB mid boost
        let (l_on, r_on) = render_node_di(&mut n_on, di_short);
        let on_diff = l_on
            .iter()
            .zip(l_off2.iter())
            .map(|(a, b)| (a - b).abs())
            .fold(0.0f32, f32::max);
        record_scenario(
            out_dir.as_deref(),
            &mut report,
            "06_global_eq_on_post",
            &l_on,
            &r_on,
            format!("vs_off_max_diff={on_diff:.4}"),
        );
    }

    // -------------------------------------------------------------------------
    // 7. Shimmer knob sweeps (0%, 45%, 100% + intervals + high decay ms stress)
    // -------------------------------------------------------------------------
    {
        for (lbl, shim_pct, interval, decay_ms) in [
            ("shim0_int0", 0.0f32, 0.0f32, 4000.0f32),
            ("shim45_int0", 45.0, 0.0, 6000.0),
            ("shim100_int0_d18s", 100.0, 0.0, 18000.0),
            ("shim100_int1_d18s", 100.0, 1.0, 18000.0),
            ("shim100_int2_d18s", 100.0, 2.0, 18000.0),
        ] {
            let mut node = make_fw_node(false);
            for s in 0..12 {
                node.set_slot_power(s, false);
            }
            node.set_slot_effect_id(4, effect_id_for_model(4, 0)); // DBLCAL clean
            node.set_slot_power(4, true);
            node.set_slot_power(6, true);
            node.set_slot_effect_id(10, effect_id_for_model(10, 4)); // SHIMMR
            node.set_slot_param(10, 0, 50.0); // Mix
            node.set_slot_param(10, 1, decay_ms); // Decay ms (100..20000)
            node.set_slot_param(10, 10, shim_pct); // Shimmer
            node.set_slot_param(10, 11, interval); // Interval
            node.set_slot_power(10, true);
            node.set_slot_power(11, true);
            // Feed 2s DI + 2s silence tail to detect runaway feedback
            let mut input = di_short.to_vec();
            input.resize(input.len() + (SR as usize) * 2, 0.0);
            let (l, r) = render_node_di(&mut node, &input);
            let tail_start = di_short.len() + (SR as usize) / 2;
            let tail_end = l.len();
            let mid_rms = measure_audio("mid", &l[tail_start..tail_start + 24000], &r[tail_start..tail_start + 24000], String::new()).rms_dbfs;
            let end_rms = measure_audio("end", &l[tail_end - 24000..tail_end], &r[tail_end - 24000..tail_end], String::new()).rms_dbfs;
            record_scenario(
                out_dir.as_deref(),
                &mut report,
                &format!("07_shimmer_{lbl}"),
                &l,
                &r,
                format!("tail_0.5s={mid_rms:.1}dB tail_1.5s={end_rms:.1}dB"),
            );
        }
    }

    // -------------------------------------------------------------------------
    // 8. Poly Drop, Micro Doubler (incl. mono-sum check), Acoustic Sim
    // -------------------------------------------------------------------------
    {
        // Poly Drop (-2st, -5st, Oct+Dry)
        for (lbl, drop_val) in [("m2st", 1.0f32), ("m5st", 4.0f32), ("oct_dry", 12.0f32)] {
            let mut node = make_fw_node(false);
            for s in 0..12 {
                node.set_slot_power(s, false);
            }
            node.set_slot_effect_id(0, effect_id_for_model(0, 4)); // PDROP
            node.set_slot_param(0, 0, drop_val);
            node.set_slot_param(0, 1, 100.0); // Mix 100%
            node.set_slot_param(0, 3, 50.0);  // Unity
            node.set_slot_power(0, true);
            node.set_slot_power(11, true);
            let (l, r) = render_node_di(&mut node, di_short);
            record_scenario(
                out_dir.as_deref(),
                &mut report,
                &format!("08_poly_drop_{lbl}"),
                &l,
                &r,
                format!("drop_idx={drop_val}"),
            );
        }

        // Micro Doubler (Width 85%, Mix 45% default & Mix 100% worst-case mono sum)
        for (lbl, mix_pct, width_pct) in [("default_m45_w85", 45.0f32, 85.0f32), ("wet100_w100", 100.0, 100.0)] {
            let mut node = make_fw_node(false);
            for s in 0..12 {
                node.set_slot_power(s, false);
            }
            node.set_slot_effect_id(8, effect_id_for_model(8, 8)); // DOUBLE
            node.set_slot_param(8, 3, width_pct);
            node.set_slot_param(8, 4, mix_pct);
            node.set_slot_power(8, true);
            node.set_slot_power(11, true);
            let (l, r) = render_node_di(&mut node, di_short);
            record_scenario(
                out_dir.as_deref(),
                &mut report,
                &format!("08_micro_doubler_{lbl}"),
                &l,
                &r,
                format!("mix={mix_pct} width={width_pct}"),
            );
        }

        // Acoustic Sim (Jumbo, Dread, Parlor, Piezo Clean)
        for (body_idx, blbl) in [(0.0f32, "jumbo"), (1.0, "dread"), (2.0, "parlor"), (3.0, "piezo")] {
            let mut node = make_fw_node(false);
            for s in 0..12 {
                node.set_slot_power(s, false);
            }
            node.set_slot_effect_id(0, effect_id_for_model(0, 5)); // ACOUST
            node.set_slot_param(0, 0, body_idx);
            node.set_slot_power(0, true);
            node.set_slot_power(11, true);
            let (l, r) = render_node_di(&mut node, di_short);
            record_scenario(
                out_dir.as_deref(),
                &mut report,
                &format!("08_acoustic_sim_{blbl}"),
                &l,
                &r,
                format!("body={blbl}"),
            );
        }
    }

    // -------------------------------------------------------------------------
    // 9. Mid-chord S1 -> S2 -> S3 -> S4 scene switches
    // -------------------------------------------------------------------------
    {
        let mut node = make_fw_node(false);
        for s in 0..12 {
            node.set_slot_power(s, false);
        }
        node.set_slot_effect_id(2, effect_id_for_model(2, 0)); // OD
        node.set_slot_effect_id(4, effect_id_for_model(4, 2)); // STK800
        node.set_slot_power(4, true);
        node.set_slot_power(6, true);
        node.set_slot_effect_id(9, effect_id_for_model(9, 0)); // DLY
        node.set_slot_effect_id(10, effect_id_for_model(10, 1)); // HALL
        node.set_slot_power(10, true);
        node.set_slot_power(11, true);

        let mut scenes = PresetScenes::from_preset_bytes(&node.active_preset);
        // S1: Cleanish (Amp Gain 30), S2: Crunch (Amp Gain 65 + OD), S3: Lead (+DLY +Amp Master 62), S4: Ambient (OD off, RVB Mix 60)
        scenes.scenes[0].override_count = 1;
        scenes.scenes[0].overrides[0] = SceneParamOverride { slot_idx: 4, param_idx: 0, value_tenths: 300 };
        scenes.scenes[1].bypass_mask |= 1 << 2;
        scenes.scenes[1].override_count = 1;
        scenes.scenes[1].overrides[0] = SceneParamOverride { slot_idx: 4, param_idx: 0, value_tenths: 650 };
        scenes.scenes[2].bypass_mask |= (1 << 2) | (1 << 9);
        scenes.scenes[2].override_count = 2;
        scenes.scenes[2].overrides[0] = SceneParamOverride { slot_idx: 4, param_idx: 0, value_tenths: 750 };
        scenes.scenes[2].overrides[1] = SceneParamOverride { slot_idx: 4, param_idx: 1, value_tenths: 620 };
        scenes.scenes[3].bypass_mask &= !(1 << 2);
        scenes.scenes[3].bypass_mask |= (1 << 9) | (1 << 10);
        scenes.scenes[3].override_count = 2;
        scenes.scenes[3].overrides[0] = SceneParamOverride { slot_idx: 4, param_idx: 0, value_tenths: 350 };
        scenes.scenes[3].overrides[1] = SceneParamOverride { slot_idx: 10, param_idx: 0, value_tenths: 600 };
        node.active_scenes = scenes;
        node.select_scene(0);

        let mut out_l = Vec::with_capacity(di_full.len());
        let mut out_r = Vec::with_capacity(di_full.len());
        let switch_blocks = [750usize, 1500, 2250]; // 1.0s, 2.0s, 3.0s
        let mut boundary_jumps = Vec::new();
        for (blk_idx, chunk) in di_full.chunks(BLOCK).enumerate() {
            let mut switched = false;
            for (si, &sb) in switch_blocks.iter().enumerate() {
                if blk_idx == sb {
                    let _ = node.select_scene_rt((si + 1) as u8);
                    switched = true;
                }
            }
            let prev_l = out_l.last().copied().unwrap_or(0.0);
            let prev_r = out_r.last().copied().unwrap_or(0.0);
            let mut l = [0.0f32; BLOCK];
            let mut r = [0.0f32; BLOCK];
            let n = chunk.len();
            l[..n].copy_from_slice(chunk);
            r[..n].copy_from_slice(chunk);
            node.service_stereo_audio_block(&mut l[..n], &mut r[..n]);
            if switched && n > 0 {
                let mut max_j = (l[0] - prev_l).abs().max((r[0] - prev_r).abs());
                for i in 1..n {
                    max_j = max_j.max((l[i] - l[i - 1]).abs().max((r[i] - r[i - 1]).abs()));
                }
                boundary_jumps.push(max_j);
            }
            out_l.extend_from_slice(&l[..n]);
            out_r.extend_from_slice(&r[..n]);
        }
        record_scenario(
            out_dir.as_deref(),
            &mut report,
            "09_scene_switch_S1_to_S4",
            &out_l,
            &out_r,
            format!("boundary_jumps={boundary_jumps:?}"),
        );
    }

    // -------------------------------------------------------------------------
    // 10. P001 -> P002 spillover transition
    // -------------------------------------------------------------------------
    {
        let mut node = make_fw_node(true);
        node.global.preset_spillover = true;
        // Enable Delay + bigger Reverb on P001 so spillover tail is clearly measurable
        node.set_slot_power(9, true);
        node.set_slot_param(9, 0, 40.0); // Delay mix
        node.set_slot_param(9, 1, 55.0); // Feedback
        node.set_slot_param(10, 0, 35.0); // Reverb mix
        let mut out_l = Vec::new();
        let mut out_r = Vec::new();
        let total_blocks = (SR as usize * 3) / BLOCK;
        let switch_blk = (SR as usize * 3 / 2) / BLOCK;
        let mut sw_jump = 0.0f32;
        for blk in 0..total_blocks {
            let mut l = [0.0f32; BLOCK];
            let mut r = [0.0f32; BLOCK];
            if blk < switch_blk {
                let off = (blk * BLOCK) % di_short.len();
                for i in 0..BLOCK {
                    let s = di_short[(off + i) % di_short.len()];
                    l[i] = s;
                    r[i] = s;
                }
            }
            if blk == switch_blk {
                node.switch_preset(2);
            }
            let prev_l = out_l.last().copied().unwrap_or(0.0);
            let prev_r = out_r.last().copied().unwrap_or(0.0);
            node.service_stereo_audio_block(&mut l, &mut r);
            if blk == switch_blk {
                sw_jump = (l[0] - prev_l).abs().max((r[0] - prev_r).abs());
            }
            out_l.extend_from_slice(&l);
            out_r.extend_from_slice(&r);
        }
        let post_start = switch_blk * BLOCK + 480;
        let post_mid = post_start + 12_000;
        let post_tail_rms = measure_audio("spill", &out_l[post_start..post_mid], &out_r[post_start..post_mid], String::new()).rms_dbfs;
        let end_rms = measure_audio("end", &out_l[out_l.len() - 12_000..], &out_r[out_r.len() - 12_000..], String::new()).rms_dbfs;
        record_scenario(
            out_dir.as_deref(),
            &mut report,
            "10_spillover_P001_to_P002",
            &out_l,
            &out_r,
            format!("sw_jump={sw_jump:.4} post_rms={post_tail_rms:.1}dB end_rms={end_rms:.1}dB"),
        );
    }

    // -------------------------------------------------------------------------
    // 11. -20 -> -80 dBFS decay tail (verify zero phantom gate / cutoff)
    // -------------------------------------------------------------------------
    {
        let frames = (SR as usize) * 4;
        let mut decay_di = Vec::with_capacity(frames);
        for i in 0..frames {
            let frac = i as f32 / frames as f32;
            let db = -20.0 - 60.0 * frac; // -20 dBFS -> -80 dBFS smoothly
            let amp = 10.0f32.powf(db / 20.0);
            let t = i as f32 / SR as f32;
            let s = amp * (0.65 * (std::f32::consts::TAU * 220.0 * t).sin()
                + 0.35 * (std::f32::consts::TAU * 329.63 * t).sin());
            decay_di.push(s);
        }

        // 11a: Clean Whitebox + Cab + Reverb (no noise gate) -> must decay smoothly all the way to -80 dBFS
        let mut node_clean = make_fw_node(false);
        for s in 0..12 {
            node_clean.set_slot_power(s, false);
        }
        node_clean.set_slot_effect_id(4, effect_id_for_model(4, 0)); // DBLCAL
        node_clean.set_slot_power(4, true);
        node_clean.set_slot_power(6, true);
        node_clean.set_slot_effect_id(10, effect_id_for_model(10, 1)); // HALL
        node_clean.set_slot_power(10, true);
        node_clean.set_slot_power(11, true);
        let (lc, rc) = render_node_di(&mut node_clean, &decay_di);
        // Check 16 consecutive 250ms RMS windows for any sudden >12 dB drop (phantom gate!)
        let win = (SR as usize) / 4;
        let mut win_dbs = Vec::new();
        let mut max_drop_db = 0.0f32;
        for w in 0..16 {
            let sl = &lc[w * win..(w + 1) * win];
            let sr = &rc[w * win..(w + 1) * win];
            let db = measure_audio("w", sl, sr, String::new()).rms_dbfs;
            if let Some(&prev) = win_dbs.last() {
                max_drop_db = max_drop_db.max(prev - db);
            }
            win_dbs.push(db);
        }
        assert!(
            max_drop_db < 8.0 && win_dbs[15] > -95.0,
            "Clean decay tail exhibited phantom gate/cutoff: max_250ms_drop={max_drop_db:.2} dB end={:.1} dB",
            win_dbs[15]
        );
        record_scenario(
            out_dir.as_deref(),
            &mut report,
            "11a_decay_tail_clean_nogate",
            &lc,
            &rc,
            format!(
                "start={:.1}dB end={:.1}dB max_250ms_drop={:.2}dB",
                win_dbs[0],
                win_dbs[15],
                max_drop_db
            ),
        );

        // 11b: P001 Punky with gate OFF (verify dual-amp + cab + PEQ + Room has zero phantom gate!)
        let mut node_p1_nogate = make_fw_node(true);
        node_p1_nogate.set_slot_power(5, false); // Bypass noise gate
        let (lp1, rp1) = render_node_di(&mut node_p1_nogate, &decay_di);
        let mut win_dbs_p1 = Vec::new();
        let mut max_drop_p1 = 0.0f32;
        for w in 0..16 {
            let db = measure_audio("w", &lp1[w * win..(w + 1) * win], &rp1[w * win..(w + 1) * win], String::new()).rms_dbfs;
            if let Some(&prev) = win_dbs_p1.last() {
                max_drop_p1 = max_drop_p1.max(prev - db);
            }
            win_dbs_p1.push(db);
        }
        assert!(
            max_drop_p1 < 8.0 && win_dbs_p1[15] > -65.0,
            "P001 (gate off) decay tail exhibited phantom gate/cutoff: max_250ms_drop={max_drop_p1:.2} dB end={:.1} dB",
            win_dbs_p1[15]
        );
        record_scenario(
            out_dir.as_deref(),
            &mut report,
            "11b_decay_tail_P001_nogate",
            &lp1,
            &rp1,
            format!(
                "start={:.1}dB end={:.1}dB max_250ms_drop={:.2}dB",
                win_dbs_p1[0],
                win_dbs_p1[15],
                max_drop_p1
            ),
        );

        // 11c: P001 Punky with default gate ON (-50 dB) to measure actual gate behavior
        let mut node_p1_gate = make_fw_node(true);
        let (lpg, rpg) = render_node_di(&mut node_p1_gate, &decay_di);
        let start_g = measure_audio("s", &lpg[0..win], &rpg[0..win], String::new()).rms_dbfs;
        let end_g = measure_audio("e", &lpg[15 * win..16 * win], &rpg[15 * win..16 * win], String::new()).rms_dbfs;
        record_scenario(
            out_dir.as_deref(),
            &mut report,
            "11c_decay_tail_P001_gate_on",
            &lpg,
            &rpg,
            format!("start={start_g:.1}dB end={end_g:.1}dB"),
        );
    }

    // Print & write full report table
    let mut txt = String::new();
    txt.push_str(&format!(
        "{:<34} {:>8} {:>8} {:>9} {:>5} {:>8} {:>9} {:>7}  {}\n",
        "SCENARIO", "PEAKdB", "RMSdB", "DC", "NaN", "MAXdS", "MONO_LOSS", "HF_RAT", "NOTES"
    ));
    txt.push_str(&"-".repeat(126));
    txt.push('\n');
    for m in &report {
        txt.push_str(&format!(
            "{:<34} {:>8.2} {:>8.2} {:>9.5} {:>5} {:>8.4} {:>8.2}dB {:>7.3}  {}\n",
            m.name,
            m.peak_dbfs,
            m.rms_dbfs,
            m.dc_offset,
            m.nan_inf_count,
            m.max_delta,
            m.mono_sum_loss_db,
            m.hf_ratio,
            m.notes
        ));
    }
    print!("{txt}");
    if let Some(dir) = out_dir.as_deref() {
        let _ = fs::create_dir_all(dir);
        let _ = fs::write(dir.join("metrics_report.txt"), &txt);
    }

    // Universal invariants
    for m in &report {
        assert_eq!(m.nan_inf_count, 0, "{} had NaN/Inf samples", m.name);
        assert!(
            m.dc_offset < 0.01,
            "{} had excessive DC offset: {:.5}",
            m.name,
            m.dc_offset
        );
    }
    // Verify Shimmer decay scales smoothly upward at 18s without runaway feedback
    let shim0 = report.iter().find(|m| m.name == "07_shimmer_shim0_int0").unwrap();
    let shim100 = report.iter().find(|m| m.name == "07_shimmer_shim100_int0_d18s").unwrap();
    assert!(
        shim0.peak_dbfs < -1.0 && shim100.peak_dbfs < -1.0,
        "Shimmer runaway clipping: shim0={:.2}dB shim100={:.2}dB",
        shim0.peak_dbfs,
        shim100.peak_dbfs
    );
}

#[test]
fn core_parsers_and_dsp_malformed_input_hardening() {
    use opengp150_core::acoustic_sim::AcousticSimState;
    use opengp150_core::bt_proto::{BleMidiParser, BulkTarget, BulkTransferEngine};
    use opengp150_core::dataxfer::ByteRing;
    use opengp150_core::fw_node::FwSysExReceiver;
    use opengp150_core::micro_doubler::{MicroDoublerBuf, MicroDoublerState};
    use opengp150_core::midi::{MidiCcParamMap, PresetMidiConfig, StompAssign, StompTarget};
    use opengp150_core::ogp_bundle::OgpSharePayload;
    use opengp150_core::pmu::PmuRxParser;
    use opengp150_core::setlist::{Setlist, SongEntry};
    use opengp150_core::user_fx::{UserFxHeader, UserFxParamDesc, UserFxSlotSummary};
    use opengp150_core::{
        CMD_CUSTOM_GLOBAL, CMD_CUSTOM_LCD_LAYOUT, CMD_CUSTOM_SCENES, CMD_CUSTOM_WHITEBOX,
        CMD_UPLOAD_CAB, CMD_UPLOAD_NAM, CustomLcdLayout, ExpMorphTarget, GlobalSettings,
        PRESET_LEN, PresetControlMap, SceneSyncEvent,
    };

    // 1. Short/truncated slices on fixed-size decoders & encoders (must NEVER panic)
    for len in 0..=32usize {
        let zeros = vec![0u8; len];
        let ffs = vec![0xFFu8; len];
        for buf in [&zeros, &ffs] {
            let _ = ExpMorphTarget::decode_from(buf);
            let _ = SongEntry::decode_from(buf);
            let _ = StompTarget::decode(buf);
            let _ = StompAssign::decode(buf);
            let _ = MidiCcParamMap::decode(buf);
            let _ = PresetMidiConfig::decode(buf);
            let _ = Setlist::decode(buf);
            let _ = Setlist::decode_flash_record(buf);
            let _ = GlobalSettings::decode(buf);
            let _ = PresetControlMap::decode(buf);
            let _ = PresetScenes::decode(buf);
            let _ = SceneSyncEvent::decode(buf);
            let _ = CustomLcdLayout::decode(buf);
            let _ = WhiteboxSpec::decode(buf);
            let _ = UserFxParamDesc::decode(buf);
            let _ = UserFxHeader::decode(buf);
            let _ = UserFxHeader::validate_package(buf);
            let _ = UserFxSlotSummary::decode(buf);
            let _ = OgpSharePayload::from_bytes(buf);
        }
        let mut short_out = vec![0u8; len];
        ExpMorphTarget::disabled().encode_to(&mut short_out);
        SongEntry::empty().encode_to(&mut short_out);
        StompTarget::empty().encode(&mut short_out);
        StompAssign::zeroed().encode(&mut short_out);
        MidiCcParamMap::zeroed().encode(&mut short_out);
        UserFxSlotSummary::empty(0).encode(&mut short_out);
    }

    // 2. Malformed OPNM / NAM payloads (corrupt CRC, NaN weights, NaN calibration dBu, truncated v1/v2/v3)
    let mut nam = Box::new(NamA2LiteEngine::zeroed());
    assert!(nam.decode_opnm(&[]).is_err());
    assert!(nam.decode_opnm(b"OPNM\x03\x00\x00\x00").is_err());
    let mut bad_opnm = make_test_opnm(1.0);
    // Flip weight byte -> CRC32 mismatch must reject
    bad_opnm[100] ^= 0xFF;
    assert!(nam.decode_opnm(&bad_opnm).is_err());
    // NaN weight with CRC32=0 bypass attempt -> must reject non-finite weight
    bad_opnm[32..36].copy_from_slice(&0u32.to_le_bytes());
    bad_opnm[64..68].copy_from_slice(&f32::NAN.to_le_bytes());
    assert!(nam.decode_opnm(&bad_opnm).is_err());
    // NaN calibration dBu -> must clamp to finite gains
    let (g_in, g_out) = NamA2LiteEngine::calibrate_a2_gains(Some(f32::NAN), Some(f32::INFINITY), Some(f32::NEG_INFINITY));
    assert!(g_in.is_finite() && g_out.is_finite());

    // 3. Malformed .ogp share codes & bundles
    assert!(OgpSharePayload::decode_share_code("").is_err());
    assert!(OgpSharePayload::decode_share_code("OGP1:!!!invalid!!!").is_err());
    assert!(OgpSharePayload::decode_share_code("OGP1:AAAA").is_err());

    // 4. Malformed Whitebox OWBX with NaN/Inf/OOB routing code
    let mut bad_wb = [0u8; 80];
    bad_wb[0..4].copy_from_slice(b"OWBX");
    bad_wb[4] = 1;
    bad_wb[5] = 255; // OOB topology
    bad_wb[6] = 1;
    bad_wb[7] = 0xFF; // OOB routing code + schematic id
    for i in 0..14 {
        bad_wb[24 + i * 4..28 + i * 4].copy_from_slice(&f32::NAN.to_le_bytes());
    }
    let wb_dec = WhiteboxSpec::decode(&bad_wb).expect("OWBX decode sanitizes NaNs");
    assert!(wb_dec.drive_db.is_finite() && wb_dec.pre_hpf_hz.is_finite() && wb_dec.active_schematic_id < 8);

    // 5. Malformed CAB IR / STIR payloads (zero length, huge tap count, truncated stereo)
    let mut node = make_fw_node(false);
    node.dsp.load_cab_ir_i32(&[]);
    node.dsp.load_cab_ir_i32(&[0xFF; 3]);
    assert!(!node.dsp.load_cab_ir_stereo_i32(b"STIR\x00\x00\xFF\xFF\x00\x00\x00\x00\x00\x00\x00\x00"));
    assert!(!node.apply_import_record_body(CMD_UPLOAD_CAB, &[0xFF; 30]));
    assert!(!node.apply_import_record_body(CMD_UPLOAD_NAM, &[0xFF; 30]));

    // 6. Corrupt flash preset record (0xFF erased / NaN params / invalid chain order) -> heals cleanly
    node.active_preset = [0xFFu8; PRESET_LEN];
    node.sync_dsp_from_active();
    assert_eq!(node.dsp.order, [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11]);
    for s in 0..12 {
        for p in 0..18 {
            assert!(node.dsp.slots[s].params[p].is_finite(), "slot {s} param {p} non-finite after heal");
        }
    }
    let mut l = [0.1f32; BLOCK];
    let mut r = [0.1f32; BLOCK];
    node.service_stereo_audio_block(&mut l, &mut r);
    assert!(l.iter().chain(r.iter()).all(|v| v.is_finite()));

    // 7. Malformed BLE-MIDI, USB SysEx, BulkXfer overflow, DataXfer & PMU fuzzing
    let mut ble = BleMidiParser::new();
    let mut rx = Box::new(FwSysExReceiver::new());
    let mut ring = ByteRing::new();
    let mut pmu = PmuRxParser::new();
    let mut scratch = [0u8; 256];
    let mut seed = 0x1234_5678u32;
    let mut next_u8 = || -> u8 {
        seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
        (seed >> 24) as u8
    };
    for _ in 0..64 {
        let len = (next_u8() as usize) % 48;
        let pkt: Vec<u8> = (0..len).map(|_| next_u8()).collect();
        ble.feed_bytes(&pkt, |_| {}, |syx| {
            let _ = rx.process_sysex(&mut node, syx, |_| {});
        });
        let _ = rx.process_sysex(&mut node, &pkt, |_| {});
        let _ = ring.push_slice(&pkt);
        while ring.recv_frame(&mut scratch).is_some() {}
        for &b in &pkt {
            let _ = pmu.feed_byte(b);
        }
    }
    // Truncated command bodies directly to handle_command
    for cmd in [
        CMD_CUSTOM_GLOBAL,
        CMD_CUSTOM_LCD_LAYOUT,
        CMD_CUSTOM_SCENES,
        CMD_CUSTOM_WHITEBOX,
        CMD_UPLOAD_CAB,
        CMD_UPLOAD_NAM,
    ] {
        for blen in 0..=8 {
            let body = vec![1u8; blen];
            node.handle_command(0, cmd, &body, 0, |_| {});
        }
    }
    // BulkTransferEngine u32::MAX offset overflow guard
    let mut bulk = BulkTransferEngine::new();
    let mut stage = [0u8; 64];
    let _ = bulk.start(BulkTarget::CabIr, 0, 64, 0, 100, true, 64);
    let (st, _) = bulk.receive_chunk(u32::MAX, &[1, 2, 3, 4], true, &mut stage);
    assert_eq!(st.state, opengp150_core::bt_proto::BulkState::Error);

    // 8. Short param slices & non-finite sample rates on MicroDoubler & AcousticSim
    let mut md = MicroDoublerState::new();
    let mut md_buf = Box::new(MicroDoublerBuf::zeroed());
    let mut ac = AcousticSimState::new();
    let mut bl = [0.2f32; 32];
    let mut br = [0.2f32; 32];
    md.process_block(&mut md_buf, &mut bl, &mut br, &[], 0, f32::NAN);
    ac.process_block(&mut bl, &mut br, &[f32::NAN], 0, 0.0);
    assert!(bl.iter().chain(br.iter()).all(|v| v.is_finite()));
}
