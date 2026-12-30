// SPDX-License-Identifier: GPL-3.0-only
// OpenGP150-Core — Clean-room no_std 12-block guitar multi-effects DSP engine.

use core::f32::consts::{FRAC_1_SQRT_2, FRAC_PI_2, LN_2, PI, TAU};
use core::sync::atomic::{AtomicBool, Ordering};
use crate::cab_sim::{
    CAB_ROOM_BUF_LEN, CabMicModel, CabRoomType, WhiteboxCabEngine, WhiteboxCabId,
};
use crate::nam::NamA2LiteEngine;
use crate::simd_arm::{fft_cmac_64_bins, fir_dot4_f32, fir_dot8_f32, fir_dot_f32, fma_f32, fms_f32};
use crate::whitebox::{
    BuiltinAmpId, PowerAmpTransformer, PowerTubeVoice, ReactiveCabLoad, WhiteboxEngine,
    WhiteboxSpec, adaa1_asym, adaa1_asym_precomp, adaa1_softclip,
};
use crate::{
    BLOCK_COUNT, CustomDspTestReport, DrumState, GlobalSettings, NAM_GAIN_PARAM_IDX,
    NAM_IN_CAL_PARAM_IDX, NAM_PRES_PARAM_IDX, NAM_PWR_AMP_PARAM_IDX, NAM_RES_PARAM_IDX,
    SAMPLE_RATE, default_effect_id_for_category, effect_category_from_id, effect_model_from_id,
};

/// Real-amp audio-taper NAM pre-gain (`0.0 => 0.0` silence, `1.0 => 0.04x / -28 dB`,
/// `5.0 => 1.0x / 0 dB` unity, `10.0 => 5.6234x / +15 dB` linear input boost).
#[inline]
pub fn nam_gain_knob_to_linear(knob: f32) -> f32 {
    let g = if knob.is_finite() { knob.clamp(0.0, 10.0) } else { 5.0 };
    if g <= 0.001 {
        0.0
    } else if g <= 5.0 {
        let t = g * 0.2;
        t * t
    } else {
        exp10_db((g - 5.0) * 3.0)
    }
}

/// NAM Output Volume conversion (`<= -23.95 dB => 0.0` true mute, else `10^(dB/20)`).
#[inline]
pub fn nam_volume_to_linear(db: f32) -> f32 {
    if !db.is_finite() {
        1.0
    } else if db <= -23.95 {
        0.0
    } else {
        exp10_db(db.clamp(-24.0, 12.0))
    }
}

/// Runtime gate for Dynamics Gain Reduction (`GR`) metering.
///
/// Kept `false` on Home/Menu/non-dynamics screens so the audio ISR does zero GR dB math
/// and zero extra telemetry work when the user is not actively editing a Comp/NR block.
pub static GR_METER_ACTIVE: AtomicBool = AtomicBool::new(false);

/// Enables or disables live Dynamics Gain Reduction metering.
#[inline]
pub fn set_gr_meter_active(active: bool) {
    GR_METER_ACTIVE.store(active, Ordering::Relaxed);
}

/// Returns whether live Dynamics Gain Reduction metering is currently active.
#[inline]
pub fn is_gr_meter_active() -> bool {
    GR_METER_ACTIVE.load(Ordering::Relaxed)
}

/// Sanitizes an audio meter peak value (`NaN`/`Inf` -> `0.0`, clamped to `[0.0, 4.0]`).
#[inline]
pub fn sanitize_meter_peak(v: f32) -> f32 {
    if v.is_finite() {
        v.clamp(0.0, 4.0)
    } else {
        0.0
    }
}

/// Exact full-scale unity reference from stock GP-150 V1.1.1 (`0x1e1fc` = `980_586_112.0`, ~`-6.8 dBFS`).
pub const STOCK_AUDIO_SCALE: f32 = 980_586_112.0;

/// Exact 24-bit signed full scale inside a left-aligned 32-bit I2S word (`2^31`).
/// Ensures `0.0 dB` unity headroom across the full ADC/DAC dynamic range without +6.8 dB boost.
pub const FULL_SCALE_24_IN_32: f32 = 2_147_483_648.0;

/// Glitch-free preset-switch fade-out / fade-in length in samples (`384` samples = 8.0 ms @ 48 kHz).
pub const SWITCH_FADE_SAMPLES: u16 = 384;

/// One stereo exchange at the first enabled USB FX Loop slot. Missing return means silence, not dry pass-through.
pub struct UsbFxLoopBlock<'a> {
    send: &'a mut [[f32; crate::AUDIO_BLOCK_SAMPLES]; 2],
    returns: Option<&'a [[f32; crate::AUDIO_BLOCK_SAMPLES]; 2]>,
    visited: bool,
}

impl<'a> UsbFxLoopBlock<'a> {
    pub fn new(
        send: &'a mut [[f32; crate::AUDIO_BLOCK_SAMPLES]; 2],
        returns: Option<&'a [[f32; crate::AUDIO_BLOCK_SAMPLES]; 2]>,
    ) -> Self {
        send.fill([0.0; crate::AUDIO_BLOCK_SAMPLES]);
        Self { send, returns, visited: false }
    }

    pub fn visited(&self) -> bool {
        self.visited
    }

    fn exchange(&mut self, left: &mut [f32], right: &mut [f32]) {
        if self.visited {
            return;
        }
        self.visited = true;
        let n = left.len();
        self.send[0][..n].copy_from_slice(left);
        self.send[1][..n].copy_from_slice(right);
        if let Some(returns) = self.returns {
            left.copy_from_slice(&returns[0][..n]);
            right.copy_from_slice(&returns[1][..n]);
        } else {
            left.fill(0.0);
            right.fill(0.0);
        }
    }
}

/// Dual-gain ADC input front-end matching GP-150 hardware (`ES7243`/`ES7243E` Left `0 dB`, Right `+20 dB`).
/// DC-blocks both channels and smoothly crossfades from `Right / 10.01` (low noise floor) to
/// `Left` (high headroom) based on `env(|Left|)` with a smooth clip guard on `Right`.
#[derive(Debug, Clone, Copy)]
pub struct DualAdcInput {
    dc_l: f32,
    dc_r: f32,
    env_l: f32,
    w_smooth: f32,
    hold_samples: u16,
    pub raw_adc_peak: f32,
    pub raw_adc_block_peak: f32,
}

impl Default for DualAdcInput {
    fn default() -> Self {
        Self::new()
    }
}

impl DualAdcInput {
    pub const fn new() -> Self {
        Self {
            dc_l: 0.0,
            dc_r: 0.0,
            env_l: 0.0,
            w_smooth: 0.0,
            hold_samples: 0,
            raw_adc_peak: 0.0,
            raw_adc_block_peak: 0.0,
        }
    }

    pub fn reset(&mut self) {
        self.dc_l = 0.0;
        self.dc_r = 0.0;
        self.env_l = 0.0;
        self.w_smooth = 0.0;
        self.hold_samples = 0;
        self.raw_adc_peak = 0.0;
        self.raw_adc_block_peak = 0.0;
    }

    #[cfg_attr(target_os = "none", unsafe(link_section = ".text.itcm_dsp"))]
    #[inline(always)]
    pub fn process_sample(&mut self, raw_l: i32, raw_r: i32) -> f32 {
        self.process_sample_mode(raw_l, raw_r, crate::ADC_INPUT_MODE_DUAL_AUTO)
    }

    #[cfg_attr(target_os = "none", unsafe(link_section = ".text.itcm_dsp"))]
    #[inline(always)]
    pub fn process_sample_mode(&mut self, raw_l: i32, raw_r: i32, mode: u8) -> f32 {
        const RIGHT_GAIN_RATIO: f32 = 10.01;
        const HOLD_SAMPLES: u16 = 1920; // 40 ms @ 48 kHz eliminates Low-E 164 Hz ripple chatter
        const ENV_DECAY: f32 = 0.99985;
        const XFADE_LO: f32 = 154_464_000.0; // Stock V1.1.1: 193_080_000 * 0.8
        const XFADE_SPAN: f32 = 38_616_000.0; // Stock V1.1.1: 193_080_000 * 0.2
        const RIGHT_CLIP_GUARD: f32 = 1_750_000_000.0;
        const DC_ALPHA: f32 = 0.0008;
        const INV_SCALE: f32 = 1.0 / FULL_SCALE_24_IN_32;
        const INV_RIGHT_RATIO: f32 = 1.0 / RIGHT_GAIN_RATIO;
        const INV_XFADE_SPAN: f32 = 1.0 / XFADE_SPAN;

        let rl = raw_l as f32;
        let rr = raw_r as f32;
        if !rl.is_finite() || !rr.is_finite() {
            self.reset();
            return 0.0;
        }
        self.dc_l += DC_ALPHA * (rl - self.dc_l);
        self.dc_r += DC_ALPHA * (rr - self.dc_r);
        if !self.dc_l.is_finite() || !self.dc_r.is_finite() {
            self.reset();
            return 0.0;
        }
        let l_ac = rl - self.dc_l;
        let r_ac = rr - self.dc_r;

        let abs_l = l_ac.abs();
        if abs_l >= self.env_l {
            self.env_l = abs_l;
            self.hold_samples = HOLD_SAMPLES;
        } else if self.hold_samples > 0 {
            self.hold_samples -= 1;
        } else {
            self.env_l *= ENV_DECAY;
        }
        let combined = match mode {
            crate::ADC_INPUT_MODE_LEFT_0DB => {
                self.w_smooth = 1.0;
                l_ac
            }
            crate::ADC_INPUT_MODE_RIGHT_20DB => {
                self.w_smooth = 0.0;
                let r_safe = r_ac.clamp(-FULL_SCALE_24_IN_32, FULL_SCALE_24_IN_32);
                r_safe * INV_RIGHT_RATIO
            }
            _ => {
                let mut w_tgt = ((self.env_l - XFADE_LO) * INV_XFADE_SPAN).clamp(0.0, 1.0);
                if r_ac.abs() >= RIGHT_CLIP_GUARD {
                    self.env_l = self.env_l.max(XFADE_LO + XFADE_SPAN);
                    self.hold_samples = HOLD_SAMPLES;
                    w_tgt = 1.0;
                    // Rapid smooth transition avoids a 1-sample step click while protecting from Right rail clip.
                    self.w_smooth += 0.25 * (1.0 - self.w_smooth);
                } else if w_tgt > self.w_smooth {
                    self.w_smooth += 0.08 * (w_tgt - self.w_smooth);
                } else {
                    self.w_smooth += 0.00025 * (w_tgt - self.w_smooth);
                }
                let _ = w_tgt;
                let r_safe = r_ac.clamp(-FULL_SCALE_24_IN_32, FULL_SCALE_24_IN_32);
                (r_safe * INV_RIGHT_RATIO) * (1.0 - self.w_smooth) + l_ac * self.w_smooth
            }
        };
        if combined.is_finite() {
            let norm = combined.abs() * INV_SCALE;
            if norm > self.raw_adc_peak {
                self.raw_adc_peak = norm;
            } else {
                self.raw_adc_peak *= 0.99996;
            }
            if norm > self.raw_adc_block_peak {
                self.raw_adc_block_peak = norm;
            }
            combined * INV_SCALE
        } else {
            0.0
        }
    }

    /// Register-cached 64-sample block processor reading directly from SAI1 6-slot interleaved DMA.
    #[cfg_attr(target_os = "none", unsafe(link_section = ".text.itcm_dsp"))]
    #[inline(never)]
    pub fn process_block_sai6(&mut self, rx: &[i32], dry_l: &mut [f32; 64]) {
        self.process_block_sai6_mode(rx, dry_l, crate::ADC_INPUT_MODE_DUAL_AUTO);
    }

    /// Register-cached 64-sample block processor honoring selectable ADC Input Mode (`0=Dual Auto, 1=Left 0dB, 2=Right +20dB`).
    #[cfg_attr(target_os = "none", unsafe(link_section = ".text.itcm_dsp"))]
    #[inline(never)]
    pub fn process_block_sai6_mode(&mut self, rx: &[i32], dry_l: &mut [f32; 64], mode: u8) {
        const RIGHT_GAIN_RATIO: f32 = 10.01;
        const HOLD_SAMPLES: u16 = 1920;
        const ENV_DECAY: f32 = 0.99985;
        const XFADE_LO: f32 = 154_464_000.0;
        const XFADE_SPAN: f32 = 38_616_000.0;
        const RIGHT_CLIP_GUARD: f32 = 1_750_000_000.0;
        const DC_ALPHA: f32 = 0.0008;
        const INV_SCALE: f32 = 1.0 / FULL_SCALE_24_IN_32;
        const INV_RIGHT_RATIO: f32 = 1.0 / RIGHT_GAIN_RATIO;
        const INV_XFADE_SPAN: f32 = 1.0 / XFADE_SPAN;
        const XFADE_HI: f32 = XFADE_LO + XFADE_SPAN;

        if rx.len() < 64 * 6 {
            dry_l.fill(0.0);
            return;
        }
        let mut dc_l = self.dc_l;
        let mut dc_r = self.dc_r;
        let mut env_l = self.env_l;
        let mut w_smooth = self.w_smooth;
        let mut hold_samples = self.hold_samples;
        let mut raw_adc_peak = self.raw_adc_peak;
        let mut raw_adc_block_peak = 0.0f32;
        if !dc_l.is_finite() || !dc_r.is_finite() {
            dc_l = 0.0;
            dc_r = 0.0;
            env_l = 0.0;
            w_smooth = 0.0;
            hold_samples = 0;
            raw_adc_peak = 0.0;
        }
        for i in 0..64 {
            let base = i * 6;
            // Safety: `rx.len() >= 64 * 6` verified above.
            let (raw_l, raw_r) = unsafe { (*rx.get_unchecked(base), *rx.get_unchecked(base + 3)) };
            let rl = raw_l as f32;
            let rr = raw_r as f32;
            dc_l += DC_ALPHA * (rl - dc_l);
            dc_r += DC_ALPHA * (rr - dc_r);
            let l_ac = rl - dc_l;
            let r_ac = rr - dc_r;

            let abs_l = l_ac.abs();
            if abs_l >= env_l {
                env_l = abs_l;
                hold_samples = HOLD_SAMPLES;
            } else if hold_samples > 0 {
                hold_samples -= 1;
            } else {
                env_l *= ENV_DECAY;
            }
            let combined = match mode {
                crate::ADC_INPUT_MODE_LEFT_0DB => {
                    w_smooth = 1.0;
                    l_ac
                }
                crate::ADC_INPUT_MODE_RIGHT_20DB => {
                    w_smooth = 0.0;
                    let r_safe = r_ac.clamp(-FULL_SCALE_24_IN_32, FULL_SCALE_24_IN_32);
                    r_safe * INV_RIGHT_RATIO
                }
                _ => {
                    let w_tgt = ((env_l - XFADE_LO) * INV_XFADE_SPAN).clamp(0.0, 1.0);
                    if r_ac.abs() >= RIGHT_CLIP_GUARD {
                        env_l = env_l.max(XFADE_HI);
                        hold_samples = HOLD_SAMPLES;
                        w_smooth += 0.25 * (1.0 - w_smooth);
                    } else if w_tgt > w_smooth {
                        w_smooth += 0.08 * (w_tgt - w_smooth);
                    } else {
                        w_smooth += 0.00025 * (w_tgt - w_smooth);
                    }
                    let r_safe = r_ac.clamp(-FULL_SCALE_24_IN_32, FULL_SCALE_24_IN_32);
                    (r_safe * INV_RIGHT_RATIO) * (1.0 - w_smooth) + l_ac * w_smooth
                }
            };
            let norm = combined.abs() * INV_SCALE;
            if norm > raw_adc_peak {
                raw_adc_peak = norm;
            } else {
                raw_adc_peak *= 0.99996;
            }
            if norm > raw_adc_block_peak {
                raw_adc_block_peak = norm;
            }
            dry_l[i] = combined * INV_SCALE;
        }
        if !dc_l.is_finite() || !dc_r.is_finite() || !raw_adc_peak.is_finite() {
            self.reset();
            dry_l.fill(0.0);
            return;
        }
        self.dc_l = dc_l;
        self.dc_r = dc_r;
        self.env_l = env_l;
        self.w_smooth = w_smooth;
        self.hold_samples = hold_samples;
        self.raw_adc_peak = raw_adc_peak;
        self.raw_adc_block_peak = raw_adc_block_peak;
    }
}

/// Bus-routing decisions for TRRS headset mic audio (`SAI1_RX_DATA02`) given `(route, usb_mode)`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TrrsMicRouting {
    /// Mix TRRS mic (scaled by `out_trim`) into live DAC Left/Right (`Main` + `Phones`).
    pub mix_to_dac: bool,
    /// Mix TRRS mic into USB Capture Ch 1–2 (guaranteed `false` in `USB_MODE_FX_LOOP`).
    pub mix_to_usb_ch12: bool,
    /// Route isolated TRRS mic onto USB Capture Ch 3–4 (replaces Dry DI on Ch 3–4).
    pub replace_usb_ch34: bool,
    /// Mix TRRS mic into USB Capture Ch 5–6 (loopback / FX Loop wet record).
    pub mix_to_usb_ch56: bool,
}

impl TrrsMicRouting {
    /// Returns `true` when USB Capture Ch 5–6 needs an explicit mic sum (i.e. not already mixed
    /// into Ch 5–6 via the live DAC loopback bus).
    #[inline]
    pub const fn usb_ch56_needs_separate_mix(self, ch56_is_dac_mix: bool) -> bool {
        self.mix_to_usb_ch56 && !(self.mix_to_dac && ch56_is_dac_mix)
    }
}

/// Computes exact TRRS headset mic bus routing for `route` (`0..=2`) and `usb_mode` (`0..=3`).
#[inline]
pub const fn trrs_mic_routing(route: u8, usb_mode: u8) -> TrrsMicRouting {
    let fx_loop = usb_mode == crate::USB_MODE_FX_LOOP;
    match route {
        crate::TRRS_MIC_ROUTE_MONITOR_LIVE => TrrsMicRouting {
            mix_to_dac: true,
            mix_to_usb_ch12: !fx_loop,
            replace_usb_ch34: false,
            mix_to_usb_ch56: true,
        },
        crate::TRRS_MIC_ROUTE_USB_34 => TrrsMicRouting {
            mix_to_dac: false,
            mix_to_usb_ch12: false,
            replace_usb_ch34: true,
            mix_to_usb_ch56: false,
        },
        _ => TrrsMicRouting {
            // TRRS_MIC_ROUTE_PHONE_CAM (0): Phone / Camera stock OTG default
            mix_to_dac: false,
            mix_to_usb_ch12: !fx_loop,
            replace_usb_ch34: false,
            mix_to_usb_ch56: true,
        },
    }
}

/// Applies TRRS headset mic routing across live DAC and USB 6-channel capture buses.
///
/// - When `ch56_is_dac_mix` is `true` (Normal/Dry/Reamp), `usb_ch56` is assumed to mirror `dac`
///   after DAC mixing, so `MONITOR_LIVE` does not double-add mic audio into `usb_ch56`.
/// - In `USB_MODE_FX_LOOP` (`ch56_is_dac_mix = false`), `usb_ch12` (the FX Loop send) is never
///   modified in any route mode.
#[cfg_attr(target_os = "none", unsafe(link_section = ".text.itcm_irq"))]
#[allow(clippy::too_many_arguments)]
pub fn apply_trrs_mic_routing(
    dac_l: &mut [f32],
    dac_r: &mut [f32],
    usb_ch12_l: &mut [f32],
    usb_ch12_r: &mut [f32],
    usb_ch34_l: &mut [f32],
    usb_ch34_r: &mut [f32],
    usb_ch56_l: &mut [f32],
    usb_ch56_r: &mut [f32],
    mic_l: &[f32],
    mic_r: &[f32],
    out_trim: f32,
    route: u8,
    usb_mode: u8,
    ch56_is_dac_mix: bool,
) -> TrrsMicRouting {
    let r = trrs_mic_routing(route, usb_mode);
    let n = mic_l
        .len()
        .min(mic_r.len())
        .min(dac_l.len())
        .min(dac_r.len())
        .min(usb_ch12_l.len())
        .min(usb_ch12_r.len())
        .min(usb_ch34_l.len())
        .min(usb_ch34_r.len())
        .min(usb_ch56_l.len())
        .min(usb_ch56_r.len());

    if r.mix_to_dac {
        let trim = if out_trim.is_finite() { out_trim.clamp(0.0, 1.0) } else { 0.0 };
        for i in 0..n {
            dac_l[i] += mic_l[i] * trim;
            dac_r[i] += mic_r[i] * trim;
        }
    }
    if r.mix_to_usb_ch12 {
        for i in 0..n {
            usb_ch12_l[i] = (usb_ch12_l[i] + mic_l[i]).clamp(-1.0, 1.0);
            usb_ch12_r[i] = (usb_ch12_r[i] + mic_r[i]).clamp(-1.0, 1.0);
        }
    }
    if r.replace_usb_ch34 {
        usb_ch34_l[..n].copy_from_slice(&mic_l[..n]);
        usb_ch34_r[..n].copy_from_slice(&mic_r[..n]);
    }
    if r.usb_ch56_needs_separate_mix(ch56_is_dac_mix) {
        for i in 0..n {
            usb_ch56_l[i] = (usb_ch56_l[i] + mic_l[i]).clamp(-1.0, 1.0);
            usb_ch56_r[i] = (usb_ch56_r[i] + mic_r[i]).clamp(-1.0, 1.0);
        }
    }
    r
}

/// Zero-allocation, `no_std` TRRS headset mic front-end (`SAI1_RX_DATA02`).
///
/// Applies a 1-pole ~80 Hz DC-blocking high-pass filter, click-free per-sample linear volume ramp
/// (~8 ms full-scale slew @ 48 kHz), and C1-smooth soft-clip protection (`|y| < 0.98`).
#[derive(Debug, Clone, Copy)]
pub struct TrrsMicProcessor {
    hp_x1_l: f32,
    hp_y1_l: f32,
    hp_x1_r: f32,
    hp_y1_r: f32,
    gain_cur: f32,
    pub block_peak: f32,
}

impl Default for TrrsMicProcessor {
    fn default() -> Self {
        Self::new()
    }
}

impl TrrsMicProcessor {
    /// 1-pole ~80 Hz HPF pole at 48 kHz: `R = exp(-2*pi*80/48000) ≈ 0.989582`.
    const HP_POLE: f32 = 0.989_582;
    /// Unity high-frequency passband gain `(1 + R) / 2`.
    const HP_GAIN: f32 = 0.5 * (1.0 + Self::HP_POLE);
    /// Full-scale linear gain ramp step per sample (`1 / 384` = 8.0 ms @ 48 kHz, click-free).
    const GAIN_SLEW_PER_SAMPLE: f32 = 1.0 / (SWITCH_FADE_SAMPLES as f32);

    pub const fn new() -> Self {
        Self {
            hp_x1_l: 0.0,
            hp_y1_l: 0.0,
            hp_x1_r: 0.0,
            hp_y1_r: 0.0,
            gain_cur: 0.0,
            block_peak: 0.0,
        }
    }

    pub fn reset(&mut self) {
        self.hp_x1_l = 0.0;
        self.hp_y1_l = 0.0;
        self.hp_x1_r = 0.0;
        self.hp_y1_r = 0.0;
        self.gain_cur = 0.0;
        self.block_peak = 0.0;
    }

    #[inline]
    pub fn current_gain(&self) -> f32 {
        self.gain_cur
    }

    #[inline]
    pub fn is_active(&self) -> bool {
        self.gain_cur > 0.0
    }

    #[inline(always)]
    fn soft_clip(x: f32) -> f32 {
        let a = x.abs();
        if a <= 0.75 {
            x
        } else {
            let over = a - 0.75;
            let shaped = 0.75 + 0.23 * over / (over + 0.23);
            if x < 0.0 { -shaped } else { shaped }
        }
    }

    #[inline(always)]
    fn step_sample(&mut self, xl_raw: f32, xr_raw: f32, target_gain: f32) -> (f32, f32) {
        let xl = if xl_raw.is_finite() { xl_raw.clamp(-4.0, 4.0) } else { 0.0 };
        let xr = if xr_raw.is_finite() { xr_raw.clamp(-4.0, 4.0) } else { 0.0 };

        let mut yl = Self::HP_GAIN * (xl - self.hp_x1_l) + Self::HP_POLE * self.hp_y1_l;
        let mut yr = Self::HP_GAIN * (xr - self.hp_x1_r) + Self::HP_POLE * self.hp_y1_r;
        if !yl.is_finite() || yl.abs() < 1.0e-20 {
            yl = 0.0;
        }
        if !yr.is_finite() || yr.abs() < 1.0e-20 {
            yr = 0.0;
        }
        self.hp_x1_l = xl;
        self.hp_y1_l = yl;
        self.hp_x1_r = xr;
        self.hp_y1_r = yr;

        let diff = target_gain - self.gain_cur;
        if diff > Self::GAIN_SLEW_PER_SAMPLE {
            self.gain_cur += Self::GAIN_SLEW_PER_SAMPLE;
        } else if diff < -Self::GAIN_SLEW_PER_SAMPLE {
            self.gain_cur -= Self::GAIN_SLEW_PER_SAMPLE;
        } else {
            self.gain_cur = target_gain;
        }

        let g = self.gain_cur;
        (Self::soft_clip(yl * g), Self::soft_clip(yr * g))
    }

    /// Processes normalized stereo TRRS mic audio into `(out_l, out_r)`.
    ///
    /// Returns `true` when mic output is non-idle (enabled or ramping down to zero), or `false`
    /// when fully disabled/muted (zeroing `out_l`/`out_r` with zero bleed).
    #[cfg_attr(target_os = "none", unsafe(link_section = ".text.itcm_irq"))]
    pub fn process_block(
        &mut self,
        in_l: &[f32],
        in_r: &[f32],
        out_l: &mut [f32],
        out_r: &mut [f32],
        active: bool,
        vol: u8,
    ) -> bool {
        let n = in_l.len().min(in_r.len()).min(out_l.len()).min(out_r.len());
        let target = if active { (vol.min(100) as f32) * 0.01 } else { 0.0 };
        if target == 0.0 && self.gain_cur == 0.0 {
            out_l[..n].fill(0.0);
            out_r[..n].fill(0.0);
            self.hp_x1_l = 0.0;
            self.hp_y1_l = 0.0;
            self.hp_x1_r = 0.0;
            self.hp_y1_r = 0.0;
            self.block_peak = 0.0;
            return false;
        }

        let mut pk = 0.0f32;
        for i in 0..n {
            let (ol, or) = self.step_sample(in_l[i], in_r[i], target);
            out_l[i] = ol;
            out_r[i] = or;
            let a = ol.abs().max(or.abs());
            if a > pk {
                pk = a;
            }
        }
        self.block_peak = pk;
        true
    }

    /// Processes `AUDIO_BLOCK_SAMPLES` frames directly from the 6-slot FCOMB=2 SAI1 RX DMA half
    /// (`rx[i*6 + 2]` = `DATA02` Left, `rx[i*6 + 5]` = `DATA02` Right).
    ///
    /// Returns `true` when mic output is active/ramping and should be routed; `false` when idle.
    #[cfg_attr(target_os = "none", unsafe(link_section = ".text.itcm_irq"))]
    pub fn process_block_sai6(
        &mut self,
        rx_sai6: &[i32],
        out_l: &mut [f32; crate::AUDIO_BLOCK_SAMPLES],
        out_r: &mut [f32; crate::AUDIO_BLOCK_SAMPLES],
        active: bool,
        vol: u8,
    ) -> bool {
        const INV_SCALE: f32 = 1.0 / FULL_SCALE_24_IN_32;
        let target = if active { (vol.min(100) as f32) * 0.01 } else { 0.0 };
        if rx_sai6.len() < crate::AUDIO_BLOCK_SAMPLES * 6 || (target == 0.0 && self.gain_cur == 0.0) {
            out_l.fill(0.0);
            out_r.fill(0.0);
            if target == 0.0 && self.gain_cur == 0.0 {
                self.hp_x1_l = 0.0;
                self.hp_y1_l = 0.0;
                self.hp_x1_r = 0.0;
                self.hp_y1_r = 0.0;
            }
            self.block_peak = 0.0;
            return false;
        }

        let mut pk = 0.0f32;
        for i in 0..crate::AUDIO_BLOCK_SAMPLES {
            let base = i * 6;
            let xl = (rx_sai6[base + 2] as f32) * INV_SCALE;
            let xr = (rx_sai6[base + 5] as f32) * INV_SCALE;
            let (ol, or) = self.step_sample(xl, xr, target);
            out_l[i] = ol;
            out_r[i] = or;
            let a = ol.abs().max(or.abs());
            if a > pk {
                pk = a;
            }
        }
        self.block_peak = pk;
        true
    }
}

pub const IR_TAPS: usize = 512;
pub const MAX_IR_TAPS: usize = 2048;
const IR_HIST_LEN: usize = MAX_IR_TAPS + 64;
pub const IR_PART_LEN: usize = 64;
pub const IR_FFT_LEN: usize = 128;
pub const IR_MAX_PARTS: usize = MAX_IR_TAPS / IR_PART_LEN; // 32 partitions x 64 = 2048 taps

#[cfg_attr(target_os = "none", unsafe(link_section = ".rodata.itcm"))]
static FFT64_REV4: [u8; 64] = [
    0, 16, 32, 48, 4, 20, 36, 52, 8, 24, 40, 56, 12, 28, 44, 60,
    1, 17, 33, 49, 5, 21, 37, 53, 9, 25, 41, 57, 13, 29, 45, 61,
    2, 18, 34, 50, 6, 22, 38, 54, 10, 26, 42, 58, 14, 30, 46, 62,
    3, 19, 35, 51, 7, 23, 39, 55, 11, 27, 43, 59, 15, 31, 47, 63,
];

#[allow(clippy::excessive_precision, clippy::approx_constant)]
#[cfg_attr(target_os = "none", unsafe(link_section = ".rodata.itcm"))]
static TWIDDLE_128_COS: [f32; 64] = [
    1.000000000, 0.998795456, 0.995184727, 0.989176510, 0.980785280, 0.970031253, 0.956940336, 0.941544065,
    0.923879533, 0.903989293, 0.881921264, 0.857728610, 0.831469612, 0.803207531, 0.773010453, 0.740951125,
    0.707106781, 0.671558955, 0.634393284, 0.595699304, 0.555570233, 0.514102744, 0.471396737, 0.427555093,
    0.382683432, 0.336889853, 0.290284677, 0.242980180, 0.195090322, 0.146730474, 0.098017140, 0.049067674,
    0.000000000, -0.049067674, -0.098017140, -0.146730474, -0.195090322, -0.242980180, -0.290284677, -0.336889853,
    -0.382683432, -0.427555093, -0.471396737, -0.514102744, -0.555570233, -0.595699304, -0.634393284, -0.671558955,
    -0.707106781, -0.740951125, -0.773010453, -0.803207531, -0.831469612, -0.857728610, -0.881921264, -0.903989293,
    -0.923879533, -0.941544065, -0.956940336, -0.970031253, -0.980785280, -0.989176510, -0.995184727, -0.998795456,
];

#[allow(clippy::excessive_precision, clippy::approx_constant)]
#[cfg_attr(target_os = "none", unsafe(link_section = ".rodata.itcm"))]
static TWIDDLE_128_SIN: [f32; 64] = [
    0.000000000, 0.049067674, 0.098017140, 0.146730474, 0.195090322, 0.242980180, 0.290284677, 0.336889853,
    0.382683432, 0.427555093, 0.471396737, 0.514102744, 0.555570233, 0.595699304, 0.634393284, 0.671558955,
    0.707106781, 0.740951125, 0.773010453, 0.803207531, 0.831469612, 0.857728610, 0.881921264, 0.903989293,
    0.923879533, 0.941544065, 0.956940336, 0.970031253, 0.980785280, 0.989176510, 0.995184727, 0.998795456,
    1.000000000, 0.998795456, 0.995184727, 0.989176510, 0.980785280, 0.970031253, 0.956940336, 0.941544065,
    0.923879533, 0.903989293, 0.881921264, 0.857728610, 0.831469612, 0.803207531, 0.773010453, 0.740951125,
    0.707106781, 0.671558955, 0.634393284, 0.595699304, 0.555570233, 0.514102744, 0.471396737, 0.427555093,
    0.382683432, 0.336889853, 0.290284677, 0.242980180, 0.195090322, 0.146730474, 0.098017140, 0.049067674,
];

#[inline(always)]
fn twiddle_128(idx: usize, inverse: bool) -> (f32, f32) {
    let k = idx & 127;
    // Safety: `k < 128`, so `k < 64` or `k - 64 < 64`, matching `TWIDDLE_128_*` len `64`.
    let (c, s) = if k < 64 {
        unsafe { (*TWIDDLE_128_COS.get_unchecked(k), *TWIDDLE_128_SIN.get_unchecked(k)) }
    } else {
        unsafe {
            (
                -*TWIDDLE_128_COS.get_unchecked(k - 64),
                -*TWIDDLE_128_SIN.get_unchecked(k - 64),
            )
        }
    };
    (c, if inverse { s } else { -s })
}

/// 32-byte cache-line aligned 128-float FFT scratch buffer for UPOLS convolution.
#[repr(C, align(32))]
struct AlignedFft([f32; IR_FFT_LEN]);

/// In-place 64-point Radix-4 DIT complex FFT (3 stages) on interleaved `(re, im)` pairs.
#[cfg_attr(target_os = "none", unsafe(link_section = ".text.itcm_dsp"))]
#[inline(never)]
fn cfft_64(buf: &mut [f32; IR_FFT_LEN], inverse: bool) {
    // Base-4 digit-reversal permutation (all `FFT64_REV4` indices `< 64`, so `b + 1 < 128`).
    for (i, &rev_u8) in FFT64_REV4.iter().enumerate() {
        let j = rev_u8 as usize;
        if i < j {
            let a = i * 2;
            let b = j * 2;
            unsafe {
                let p = buf.as_mut_ptr();
                core::ptr::swap(p.add(a), p.add(b));
                core::ptr::swap(p.add(a + 1), p.add(b + 1));
            }
        }
    }

    let s_j = if inverse { 1.0f32 } else { -1.0f32 };

    // Stage 1: radix-4 butterflies at distance 1 (twiddles = 1)
    let mut base = 0usize;
    while base < IR_FFT_LEN {
        // Safety: `base` steps by 8 (`0..=120`), so `base + 7 < 128 == IR_FFT_LEN`.
        unsafe {
            let r0 = *buf.get_unchecked(base);
            let i0 = *buf.get_unchecked(base + 1);
            let r1 = *buf.get_unchecked(base + 2);
            let i1 = *buf.get_unchecked(base + 3);
            let r2 = *buf.get_unchecked(base + 4);
            let i2 = *buf.get_unchecked(base + 5);
            let r3 = *buf.get_unchecked(base + 6);
            let i3 = *buf.get_unchecked(base + 7);

            let t0r = r0 + r2;
            let t0i = i0 + i2;
            let t1r = r0 - r2;
            let t1i = i0 - i2;
            let t2r = r1 + r3;
            let t2i = i1 + i3;
            let t3r = r1 - r3;
            let t3i = i1 - i3;

            *buf.get_unchecked_mut(base) = t0r + t2r;
            *buf.get_unchecked_mut(base + 1) = t0i + t2i;
            *buf.get_unchecked_mut(base + 4) = t0r - t2r;
            *buf.get_unchecked_mut(base + 5) = t0i - t2i;
            *buf.get_unchecked_mut(base + 2) = fms_f32(s_j, t3i, t1r);
            *buf.get_unchecked_mut(base + 3) = fma_f32(s_j, t3r, t1i);
            *buf.get_unchecked_mut(base + 6) = fma_f32(s_j, t3i, t1r);
            *buf.get_unchecked_mut(base + 7) = fms_f32(s_j, t3r, t1i);
        }
        base += 8;
    }

    // Stage 2 (sub=4, step=8 in 128-pt table) & Stage 3 (sub=16, step=2 in 128-pt table)
    for (sub, tw_step) in [(4usize, 8usize), (16usize, 2usize)] {
        let q_step = sub * 2;
        let grp_stride = sub * 8;
        let mut grp = 0usize;
        while grp < IR_FFT_LEN {
            for j in 0..sub {
                let p0 = grp + j * 2;
                let p1 = p0 + q_step;
                let p2 = p1 + q_step;
                let p3 = p2 + q_step;

                // Safety: for `(4, 8)` max `p3 + 1 = 127`; for `(16, 2)` max `p3 + 1 = 127`.
                unsafe {
                    let r0 = *buf.get_unchecked(p0);
                    let i0 = *buf.get_unchecked(p0 + 1);

                    let (r1, i1, r2, i2, r3, i3) = if j == 0 {
                        (
                            *buf.get_unchecked(p1),
                            *buf.get_unchecked(p1 + 1),
                            *buf.get_unchecked(p2),
                            *buf.get_unchecked(p2 + 1),
                            *buf.get_unchecked(p3),
                            *buf.get_unchecked(p3 + 1),
                        )
                    } else {
                        let tw1_idx = j * tw_step;
                        let (c1, s1) = twiddle_128(tw1_idx, inverse);
                        let (c2, s2) = twiddle_128(tw1_idx * 2, inverse);
                        let (c3, s3) = twiddle_128(tw1_idx * 3, inverse);
                        let x1r = *buf.get_unchecked(p1);
                        let x1i = *buf.get_unchecked(p1 + 1);
                        let x2r = *buf.get_unchecked(p2);
                        let x2i = *buf.get_unchecked(p2 + 1);
                        let x3r = *buf.get_unchecked(p3);
                        let x3i = *buf.get_unchecked(p3 + 1);
                        (
                            fms_f32(x1i, s1, x1r * c1),
                            fma_f32(x1r, s1, x1i * c1),
                            fms_f32(x2i, s2, x2r * c2),
                            fma_f32(x2r, s2, x2i * c2),
                            fms_f32(x3i, s3, x3r * c3),
                            fma_f32(x3r, s3, x3i * c3),
                        )
                    };

                    let t0r = r0 + r2;
                    let t0i = i0 + i2;
                    let t1r = r0 - r2;
                    let t1i = i0 - i2;
                    let t2r = r1 + r3;
                    let t2i = i1 + i3;
                    let t3r = r1 - r3;
                    let t3i = i1 - i3;

                    *buf.get_unchecked_mut(p0) = t0r + t2r;
                    *buf.get_unchecked_mut(p0 + 1) = t0i + t2i;
                    *buf.get_unchecked_mut(p2) = t0r - t2r;
                    *buf.get_unchecked_mut(p2 + 1) = t0i - t2i;
                    *buf.get_unchecked_mut(p1) = fms_f32(s_j, t3i, t1r);
                    *buf.get_unchecked_mut(p1 + 1) = fma_f32(s_j, t3r, t1i);
                    *buf.get_unchecked_mut(p3) = fma_f32(s_j, t3i, t1r);
                    *buf.get_unchecked_mut(p3 + 1) = fms_f32(s_j, t3r, t1i);
                }
            }
            grp += grp_stride;
        }
    }
}

/// Computes a 128-point real-input FFT into packed half-complex layout (`spec_out[0] = DC`,
/// `spec_out[1] = Nyquist`, `spec_out[2*k..+2] = (re, im)` for bins `k = 1..64`).
#[cfg_attr(target_os = "none", unsafe(link_section = ".text.itcm_dsp"))]
#[inline(never)]
pub fn rfft_128(time_in: &[f32; IR_FFT_LEN], spec_out: &mut [f32; IR_FFT_LEN]) {
    *spec_out = *time_in;
    cfft_64(spec_out, false);
    let z0r = spec_out[0];
    let z0i = spec_out[1];
    spec_out[0] = z0r + z0i;
    spec_out[1] = z0r - z0i;
    for k in 1..32usize {
        let kc = 64 - k;
        let p1 = k * 2;
        let p2 = kc * 2;
        // Safety: `k in 1..32` implies `p1 in 2..64`, `p2 in 66..128`, all `< 128`.
        unsafe {
            let r1 = *spec_out.get_unchecked(p1);
            let i1 = *spec_out.get_unchecked(p1 + 1);
            let r2 = *spec_out.get_unchecked(p2);
            let i2 = *spec_out.get_unchecked(p2 + 1);
            let er = 0.5 * (r1 + r2);
            let ei = 0.5 * (i1 - i2);
            let or = 0.5 * (i1 + i2);
            let oi = -0.5 * (r1 - r2);
            let c = *TWIDDLE_128_COS.get_unchecked(k);
            let s = *TWIDDLE_128_SIN.get_unchecked(k);
            let tr = fma_f32(c, or, s * oi);
            let ti = fms_f32(s, or, c * oi);
            *spec_out.get_unchecked_mut(p1) = er + tr;
            *spec_out.get_unchecked_mut(p1 + 1) = ei + ti;
            *spec_out.get_unchecked_mut(p2) = er - tr;
            *spec_out.get_unchecked_mut(p2 + 1) = -(ei - ti);
        }
    }
    spec_out[65] = -spec_out[65];
}

/// Computes the 128-point inverse real FFT from packed half-complex `spec_in`, multiplying by
/// `scale` (`1.0 / 64.0` recovers `time_in` after `rfft_128`; `1.0` matches `H / 64.0`).
#[cfg_attr(target_os = "none", unsafe(link_section = ".text.itcm_dsp"))]
#[inline(never)]
pub fn irfft_128(spec_in: &[f32; IR_FFT_LEN], time_out: &mut [f32; IR_FFT_LEN], scale: f32) {
    let dc = spec_in[0];
    let nyq = spec_in[1];
    time_out[0] = 0.5 * (dc + nyq);
    time_out[1] = 0.5 * (dc - nyq);
    for k in 1..32usize {
        let kc = 64 - k;
        let p1 = k * 2;
        let p2 = kc * 2;
        // Safety: `k in 1..32` implies `p1 in 2..64`, `p2 in 66..128`, all `< 128`.
        unsafe {
            let xr = *spec_in.get_unchecked(p1);
            let xi = *spec_in.get_unchecked(p1 + 1);
            let yr = *spec_in.get_unchecked(p2);
            let yi = *spec_in.get_unchecked(p2 + 1);
            let sr = xr + yr;
            let si = xi - yi;
            let dr = xr - yr;
            let di = xi + yi;
            let c = *TWIDDLE_128_COS.get_unchecked(k);
            let s = *TWIDDLE_128_SIN.get_unchecked(k);
            let or = -fma_f32(c, di, s * dr);
            let oi = fms_f32(s, di, c * dr);
            *time_out.get_unchecked_mut(p1) = 0.5 * (sr + or);
            *time_out.get_unchecked_mut(p1 + 1) = 0.5 * (si + oi);
            *time_out.get_unchecked_mut(p2) = 0.5 * (sr - or);
            *time_out.get_unchecked_mut(p2 + 1) = -0.5 * (si - oi);
        }
    }
    time_out[64] = spec_in[64];
    time_out[65] = -spec_in[65];
    cfft_64(time_out, true);
    if (scale - 1.0).abs() > 1e-6 {
        for v in time_out.iter_mut() {
            *v *= scale;
        }
    }
}
const FX_BANKS: usize = 2;
pub const DELAY_BUF_LEN: usize = 131_072; // ~2730 ms @ 48 kHz
const DELAY_BUF_MASK: usize = DELAY_BUF_LEN - 1;
const RVB_PD_LEN: usize = 16_384; // ~341 ms pre-delay @ 48 kHz
const RVB_PD_MASK: usize = RVB_PD_LEN - 1;
const RVB_DIFF_LEN: usize = 1024;
const RVB_DIFF_MASK: usize = RVB_DIFF_LEN - 1;
const RVB_FDN_LEN: usize = 8192;
const RVB_FDN_MASK: usize = RVB_FDN_LEN - 1;
const RVB_SHIM_LEN: usize = 4096;
const RVB_SHIM_MASK: usize = RVB_SHIM_LEN - 1;
const MOD_BUF_LEN: usize = 4096; // ~85 ms @ 48 kHz
const MOD_BUF_MASK: usize = MOD_BUF_LEN - 1;

#[derive(Debug, Clone, Copy)]
pub struct BiquadState {
    pub z1: f32,
    pub z2: f32,
}

impl BiquadState {
    pub const fn zeroed() -> Self {
        Self { z1: 0.0, z2: 0.0 }
    }

    #[inline(always)]
    pub fn process(&mut self, x: f32, b0: f32, b1: f32, b2: f32, a1: f32, a2: f32) -> f32 {
        let y = fma_f32(b0, x, self.z1);
        self.z1 = flush_denorm(fma_f32(b1, x, fma_f32(-a1, y, self.z2)));
        self.z2 = flush_denorm(fma_f32(b2, x, -a2 * y));
        y
    }

    #[cfg_attr(target_os = "none", unsafe(link_section = ".text.itcm_dsp"))]
    #[inline(never)]
    pub fn process_block(&mut self, buf: &mut [f32], c: [f32; 5]) {
        let (b0, b1, b2, neg_a1, neg_a2) = (c[0], c[1], c[2], -c[3], -c[4]);
        let mut z1 = self.z1;
        let mut z2 = self.z2;
        for s in buf.iter_mut() {
            let x = *s;
            let y = fma_f32(b0, x, z1);
            z1 = flush_denorm(fma_f32(b1, x, fma_f32(neg_a1, y, z2)));
            z2 = flush_denorm(fma_f32(b2, x, neg_a2 * y));
            *s = y;
        }
        self.z1 = z1;
        self.z2 = z2;
    }

    #[cfg_attr(target_os = "none", unsafe(link_section = ".text.itcm_dsp"))]
    #[inline(never)]
    pub fn process_block_3(
        buf: &mut [f32],
        s0: &mut Self,
        c0: [f32; 5],
        s1: &mut Self,
        c1: [f32; 5],
        s2: &mut Self,
        c2: [f32; 5],
        out_gain: f32,
    ) {
        let (b00, b01, b02, na01, na02) = (c0[0], c0[1], c0[2], -c0[3], -c0[4]);
        let (b10, b11, b12, na11, na12) = (c1[0], c1[1], c1[2], -c1[3], -c1[4]);
        let (b20, b21, b22, na21, na22) = (c2[0], c2[1], c2[2], -c2[3], -c2[4]);
        let (mut z01, mut z02) = (s0.z1, s0.z2);
        let (mut z11, mut z12) = (s1.z1, s1.z2);
        let (mut z21, mut z22) = (s2.z1, s2.z2);
        for x_ref in buf.iter_mut() {
            let x0 = *x_ref;
            let y0 = fma_f32(b00, x0, z01);
            z01 = flush_denorm(fma_f32(b01, x0, fma_f32(na01, y0, z02)));
            z02 = flush_denorm(fma_f32(b02, x0, na02 * y0));
            let y1 = fma_f32(b10, y0, z11);
            z11 = flush_denorm(fma_f32(b11, y0, fma_f32(na11, y1, z12)));
            z12 = flush_denorm(fma_f32(b12, y0, na12 * y1));
            let y2 = fma_f32(b20, y1, z21);
            z21 = flush_denorm(fma_f32(b21, y1, fma_f32(na21, y2, z22)));
            z22 = flush_denorm(fma_f32(b22, y1, na22 * y2));
            *x_ref = y2 * out_gain;
        }
        s0.z1 = z01; s0.z2 = z02;
        s1.z1 = z11; s1.z2 = z12;
        s2.z1 = z21; s2.z2 = z22;
    }
}

/// Large 32-bit `f32` delay, reverb FDN/diffuser/pre-delay/shimmer, and stereo modulation lines.
/// On ARM bare-metal (`target_os = "none"`), resides in cacheable `.sdram_bss` (`~1.52 MiB`), freeing `~176 KiB` of OCRAM.
/// Each ring line includes `+64` floats (`+256 B` = 8 L1 D-cache sets) staggering to eliminate 4-way set-conflict thrashing.
const RING_CACHE_STAGGER: usize = 64;

const CAB_DELAY_LEN: usize = 1024; // ~21.3 ms @ 48 kHz for Cab Phase/Delay alignment
#[allow(dead_code)]
const CAB_DELAY_MASK: usize = CAB_DELAY_LEN - 1;

#[derive(Clone, Copy)]
struct SlotEqState {
    l: [BiquadState; 7],
    r: [BiquadState; 7],
    cached_key: [u32; 19],
    cached_coeffs: [[f32; 5]; 7],
    cached_flags: u8,
    cached_lvl: f32,
}

impl SlotEqState {
    const fn zeroed() -> Self {
        Self {
            l: [BiquadState::zeroed(); 7],
            r: [BiquadState::zeroed(); 7],
            cached_key: [0; 19],
            cached_coeffs: [[1.0, 0.0, 0.0, 0.0, 0.0]; 7],
            cached_flags: 0,
            cached_lvl: 1.0,
        }
    }
}

/// Per-channel auxiliary filter / ADAA1 / slew-rate state for exact pedal schematics.
#[derive(Debug, Clone, Copy)]
pub struct DstAuxCh {
    pub adaa_u: f32,
    pub adaa_f1: f32,
    pub adaa2_u: f32,
    pub adaa2_f1: f32,
    pub slew: f32,
    pub f1: f32,
    pub f2: f32,
    pub f3: f32,
    pub bq0: BiquadState,
    pub bq1: BiquadState,
    pub tone_key: u64,
    pub tone_bq0: [f32; 5],
    pub tone_bq1: [f32; 5],
    pub tone_a0: f32,
}

impl DstAuxCh {
    pub const fn zeroed() -> Self {
        Self {
            adaa_u: 0.0,
            adaa_f1: 0.0,
            adaa2_u: 0.0,
            adaa2_f1: 0.0,
            slew: 0.0,
            f1: 0.0,
            f2: 0.0,
            f3: 0.0,
            bq0: BiquadState::zeroed(),
            bq1: BiquadState::zeroed(),
            tone_key: u64::MAX,
            tone_bq0: [1.0, 0.0, 0.0, 0.0, 0.0],
            tone_bq1: [1.0, 0.0, 0.0, 0.0, 0.0],
            tone_a0: 0.0,
        }
    }
}

#[repr(C, align(32))]
pub struct OcramHotFxLines {
    pub nam_b: NamA2LiteEngine,
    pub ir_part_fft: [[f32; IR_FFT_LEN]; IR_MAX_PARTS],
    pub _pad_ir0: [f32; RING_CACHE_STAGGER],
    pub ir_fdl_l: [[f32; IR_FFT_LEN]; IR_MAX_PARTS],
    pub _pad_ir1: [f32; RING_CACHE_STAGGER],
    pub ir_fdl_r: [[f32; IR_FFT_LEN]; IR_MAX_PARTS],
    pub _pad_ir2: [f32; RING_CACHE_STAGGER],
    pub ir_b_part_fft: [[f32; IR_FFT_LEN]; IR_MAX_PARTS],
    pub _pad_irb0: [f32; RING_CACHE_STAGGER],
    pub ir_b_fdl: [[f32; IR_FFT_LEN]; IR_MAX_PARTS],
    pub _pad_irb1: [f32; RING_CACHE_STAGGER],
    pub rvb_diff_l: [[[f32; RVB_DIFF_LEN + RING_CACHE_STAGGER]; 4]; FX_BANKS],
    pub rvb_diff_r: [[[f32; RVB_DIFF_LEN + RING_CACHE_STAGGER]; 4]; FX_BANKS],
    pub mod_l: [[f32; MOD_BUF_LEN + RING_CACHE_STAGGER]; FX_BANKS],
    pub mod_r: [[f32; MOD_BUF_LEN + RING_CACHE_STAGGER]; FX_BANKS],
}

impl OcramHotFxLines {
    #[cfg(target_os = "none")]
    pub const fn zeroed() -> Self {
        Self {
            nam_b: NamA2LiteEngine::zeroed(),
            ir_part_fft: [[0.0; IR_FFT_LEN]; IR_MAX_PARTS],
            _pad_ir0: [0.0; RING_CACHE_STAGGER],
            ir_fdl_l: [[0.0; IR_FFT_LEN]; IR_MAX_PARTS],
            _pad_ir1: [0.0; RING_CACHE_STAGGER],
            ir_fdl_r: [[0.0; IR_FFT_LEN]; IR_MAX_PARTS],
            _pad_ir2: [0.0; RING_CACHE_STAGGER],
            ir_b_part_fft: [[0.0; IR_FFT_LEN]; IR_MAX_PARTS],
            _pad_irb0: [0.0; RING_CACHE_STAGGER],
            ir_b_fdl: [[0.0; IR_FFT_LEN]; IR_MAX_PARTS],
            _pad_irb1: [0.0; RING_CACHE_STAGGER],
            rvb_diff_l: [[[0.0; RVB_DIFF_LEN + RING_CACHE_STAGGER]; 4]; FX_BANKS],
            rvb_diff_r: [[[0.0; RVB_DIFF_LEN + RING_CACHE_STAGGER]; 4]; FX_BANKS],
            mod_l: [[0.0; MOD_BUF_LEN + RING_CACHE_STAGGER]; FX_BANKS],
            mod_r: [[0.0; MOD_BUF_LEN + RING_CACHE_STAGGER]; FX_BANKS],
        }
    }

    pub fn clear_ir_fdl(&mut self) {
        for p in &mut self.ir_fdl_l {
            p.fill(0.0);
        }
        for p in &mut self.ir_fdl_r {
            p.fill(0.0);
        }
    }

    pub fn clear_ir_b_fdl(&mut self) {
        for p in &mut self.ir_b_fdl {
            p.fill(0.0);
        }
    }

    pub fn clear_diff(&mut self) {
        for bank in &mut self.rvb_diff_l {
            for b in bank {
                b.fill(0.0);
            }
        }
        for bank in &mut self.rvb_diff_r {
            for b in bank {
                b.fill(0.0);
            }
        }
    }

    pub fn clear_mod(&mut self) {
        for b in &mut self.mod_l {
            b.fill(0.0);
        }
        for b in &mut self.mod_r {
            b.fill(0.0);
        }
    }

    pub fn clear_all(&mut self) {
        self.clear_ir_fdl();
        self.clear_ir_b_fdl();
        self.clear_diff();
        self.clear_mod();
    }
}

#[cfg(target_os = "none")]
struct OcramHotFxLinesCell(core::cell::UnsafeCell<OcramHotFxLines>);
#[cfg(target_os = "none")]
unsafe impl Sync for OcramHotFxLinesCell {}
#[cfg(target_os = "none")]
#[unsafe(link_section = ".ocram_bss")]
static OCRAM_HOT_FX_LINES: OcramHotFxLinesCell =
    OcramHotFxLinesCell(core::cell::UnsafeCell::new(OcramHotFxLines::zeroed()));

struct HotFxLinesHandle {
    #[cfg(not(target_os = "none"))]
    inner: Option<alloc::boxed::Box<OcramHotFxLines>>,
}

impl HotFxLinesHandle {
    const fn zeroed() -> Self {
        Self {
            #[cfg(not(target_os = "none"))]
            inner: None,
        }
    }

    #[inline]
    fn get_mut(&mut self) -> &mut OcramHotFxLines {
        #[cfg(target_os = "none")]
        {
            unsafe { &mut *OCRAM_HOT_FX_LINES.0.get() }
        }
        #[cfg(not(target_os = "none"))]
        {
            self.inner.get_or_insert_with(|| {
                let layout = core::alloc::Layout::new::<OcramHotFxLines>();
                let ptr = unsafe { alloc::alloc::alloc_zeroed(layout) as *mut OcramHotFxLines };
                if ptr.is_null() {
                    alloc::alloc::handle_alloc_error(layout);
                }
                unsafe { alloc::boxed::Box::from_raw(ptr) }
            })
        }
    }

    #[inline]
    fn try_get_mut(&mut self) -> Option<&mut OcramHotFxLines> {
        #[cfg(target_os = "none")]
        {
            Some(unsafe { &mut *OCRAM_HOT_FX_LINES.0.get() })
        }
        #[cfg(not(target_os = "none"))]
        {
            self.inner.as_deref_mut()
        }
    }
}

#[repr(C, align(32))]
pub struct FxLineMemory {
    pub delay_l: [[f32; DELAY_BUF_LEN + RING_CACHE_STAGGER]; FX_BANKS],
    pub delay_r: [[f32; DELAY_BUF_LEN + RING_CACHE_STAGGER]; FX_BANKS],
    pub rvb_predelay_l: [[f32; RVB_PD_LEN + RING_CACHE_STAGGER]; FX_BANKS],
    pub rvb_predelay_r: [[f32; RVB_PD_LEN + RING_CACHE_STAGGER]; FX_BANKS],
    pub rvb_fdn: [[[f32; RVB_FDN_LEN + RING_CACHE_STAGGER]; 8]; FX_BANKS],
    pub rvb_shim_l: [[f32; RVB_SHIM_LEN + RING_CACHE_STAGGER]; FX_BANKS],
    pub rvb_shim_r: [[f32; RVB_SHIM_LEN + RING_CACHE_STAGGER]; FX_BANKS],
    pub ir_coeffs_rev: [f32; MAX_IR_TAPS],
    pub ir_hist_l: [f32; IR_HIST_LEN],
    pub ir_hist_r: [f32; IR_HIST_LEN],
    pub ir_coeffs_rev_r: [f32; MAX_IR_TAPS],
    pub ir_part_fft_r: [[f32; IR_FFT_LEN]; IR_MAX_PARTS],
    pub cab_nam: NamA2LiteEngine,
    pub ir_b_coeffs_rev: [f32; MAX_IR_TAPS],
    pub ir_b_hist: [f32; IR_HIST_LEN],
    pub amp_mix_align_a_buf: [f32; 256],
    pub amp_mix_align_buf: [f32; 256],
    pub cab_delay_l: [f32; CAB_DELAY_LEN],
    pub cab_delay_r: [f32; CAB_DELAY_LEN],
    pub cab_room_er_l: [f32; CAB_ROOM_BUF_LEN],
    pub _pad_cr0: [f32; RING_CACHE_STAGGER],
    pub cab_room_er_r: [f32; CAB_ROOM_BUF_LEN],
    pub _pad_cr1: [f32; RING_CACHE_STAGGER],
    pub cab_room_fdn: [[f32; CAB_ROOM_BUF_LEN + RING_CACHE_STAGGER]; 4],
    pub cab_baffle_l: [f32; 256],
    pub cab_baffle_r: [f32; 256],
    pub acoustic_sim: crate::acoustic_sim::AcousticSimState,
    pub micro_doubler: crate::micro_doubler::MicroDoublerBuf,
    pub spillover: crate::spillover::SpilloverBuf,
    pub pitch_fx: PitchFxSdram,
}

pub const PITCH_FX_BUF_LEN: usize = 4096;
const PITCH_FX_MASK: usize = PITCH_FX_BUF_LEN - 1;
const PITCH_DECIM_LEN: usize = 256;
const PITCH_DECIM_MASK: usize = PITCH_DECIM_LEN - 1;

/// SDRAM-resident state & ring buffers for PRE Pitch FX (`PITCH`, `SMHARM`, `EXPPCH`).
/// Adds **0 B** DTCM and **0 B** `.ocram_bss` (`~18 KiB` in `.sdram_bss`).
#[repr(C)]
pub struct PitchFxSdram {
    pub buf_l: [f32; PITCH_FX_BUF_LEN],
    pub buf_r: [f32; PITCH_FX_BUF_LEN],
    pub decim: [f32; PITCH_DECIM_LEN],
    pub w_idx: usize,
    pub d_idx: usize,
    pub decim_phase: u8,
    pub decim_acc: f32,
    pub yin_counter: u16,
    pub detected_midi: f32,
    pub cand_midi: i8,
    pub cand_count: u8,
    pub ph: f32,
    pub d0: f32,
    pub d1: f32,
    pub ratio_s: f32,
    pub mix_s: f32,
    pub level_s: f32,
    pub aa_l: [f32; 4],
    pub aa_r: [f32; 4],
    pub tone_l: f32,
    pub tone_r: f32,
    pub last_model: u8,
    pub harm_shift_semis: f32,
}

impl PitchFxSdram {
    pub const fn zeroed() -> Self {
        Self {
            buf_l: [0.0; PITCH_FX_BUF_LEN],
            buf_r: [0.0; PITCH_FX_BUF_LEN],
            decim: [0.0; PITCH_DECIM_LEN],
            w_idx: 0,
            d_idx: 0,
            decim_phase: 0,
            decim_acc: 0.0,
            yin_counter: 0,
            detected_midi: 60.0,
            cand_midi: 60,
            cand_count: 0,
            ph: 0.0,
            d0: 1024.0,
            d1: 512.0,
            ratio_s: 1.0,
            mix_s: -1.0,
            level_s: -1.0,
            aa_l: [0.0; 4],
            aa_r: [0.0; 4],
            tone_l: 0.0,
            tone_r: 0.0,
            last_model: 255,
            harm_shift_semis: 7.0,
        }
    }

    pub fn clear(&mut self) {
        self.buf_l.fill(0.0);
        self.buf_r.fill(0.0);
        self.decim.fill(0.0);
        self.w_idx = 0;
        self.d_idx = 0;
        self.decim_phase = 0;
        self.decim_acc = 0.0;
        self.yin_counter = 0;
        self.ph = 0.0;
        self.d0 = 1024.0;
        self.d1 = 512.0;
        self.ratio_s = 1.0;
        self.mix_s = -1.0;
        self.level_s = -1.0;
        self.aa_l = [0.0; 4];
        self.aa_r = [0.0; 4];
        self.tone_l = 0.0;
        self.tone_r = 0.0;
        self.last_model = 255;
    }
}

#[inline]
fn log2_pos_fast(x: f32) -> f32 {
    let bits = x.max(1e-6).to_bits();
    let exp = ((bits >> 23) & 0xFF) as i32 - 127;
    let m = f32::from_bits((bits & 0x007F_FFFF) | 0x3F80_0000);
    let t = (m - 1.0) / (m + 1.0);
    let t2 = t * t;
    exp as f32 + t * (2.885_39 + t2 * (0.961_796_7 + 0.577_078 * t2))
}

#[inline]
fn pitch_buf_read_frac(buf: &[f32; PITCH_FX_BUF_LEN], w_idx: usize, delay: f32) -> f32 {
    let d = delay.clamp(2.0, (PITCH_FX_BUF_LEN - 4) as f32);
    let di = d as usize;
    let frac = d - di as f32;
    let i0 = w_idx.wrapping_sub(di) & PITCH_FX_MASK;
    let i1 = i0.wrapping_sub(1) & PITCH_FX_MASK;
    buf[i0] + frac * (buf[i1] - buf[i0])
}

#[inline]
fn pitch_wsola_snap_delay(
    buf: &[f32; PITCH_FX_BUF_LEN],
    w_idx: usize,
    ref_delay: f32,
    base_delay: f32,
) -> f32 {
    const CORR_LEN: usize = 32;
    const SEARCH: i32 = 128;
    let ri = (w_idx.wrapping_sub(ref_delay.clamp(4.0, (PITCH_FX_BUF_LEN - 64) as f32) as usize))
        & PITCH_FX_MASK;
    let mut best_d = base_delay;
    let mut best_corr = -1.0e9_f32;
    let mut off = -SEARCH;
    while off <= SEARCH {
        let cand = (base_delay + off as f32).clamp(64.0, (PITCH_FX_BUF_LEN - 64) as f32);
        let ci = (w_idx.wrapping_sub(cand as usize)) & PITCH_FX_MASK;
        let mut dot = 0.0f32;
        for k in (0..CORR_LEN).step_by(2) {
            dot += buf[(ri.wrapping_sub(k)) & PITCH_FX_MASK]
                * buf[(ci.wrapping_sub(k)) & PITCH_FX_MASK];
        }
        if dot > best_corr {
            best_corr = dot;
            best_d = cand;
        }
        off += 8;
    }
    best_d
}

/// Computes diatonic harmony shift in semitones from `detected_midi` given `key (0..11)`,
/// `scale (0..5)`, and `interval_idx (0..9)`.
fn diatonic_harmony_semitones(detected_midi: f32, key: usize, scale: usize, interval_idx: usize) -> f32 {
    if interval_idx == 0 {
        return -12.0;
    }
    if interval_idx == 9 {
        return 12.0;
    }
    const SCALES: [(&[i32], usize); 6] = [
        (&[0, 2, 4, 5, 7, 9, 11], 7), // Major
        (&[0, 2, 3, 5, 7, 8, 10], 7), // Minor
        (&[0, 2, 3, 5, 7, 9, 10], 7), // Dorian
        (&[0, 2, 4, 5, 7, 9, 10], 7), // Mixolydian
        (&[0, 2, 3, 5, 7, 8, 11], 7), // Harm Minor
        (&[0, 2, 4, 7, 9, 12, 14], 5), // Pentatonic
    ];
    let (degs, n_deg) = SCALES[scale.min(5)];
    let midi_i = (detected_midi + 0.5) as i32;
    let rel = (midi_i - key as i32).rem_euclid(12);
    let oct_base = midi_i - rel;
    let mut best_deg = 0usize;
    let mut best_dist = 99i32;
    for d in 0..n_deg {
        let dist = (degs[d] - rel).abs();
        if dist < best_dist {
            best_dist = dist;
            best_deg = d;
        }
    }
    let deg_delta: i32 = match interval_idx {
        1 => -5, // -6th
        2 => -4, // -5th
        3 => -3, // -4th
        4 => -2, // -3rd
        5 => 2,  // +3rd
        6 => 3,  // +4th
        7 => 4,  // +5th
        _ => 5,  // +6th
    };
    let tot = best_deg as i32 + deg_delta;
    let n_i = n_deg as i32;
    let tgt_oct = tot.div_euclid(n_i);
    let tgt_deg = tot.rem_euclid(n_i) as usize;
    let tgt_midi = oct_base + tgt_oct * 12 + degs[tgt_deg];
    (tgt_midi - midi_i).clamp(-24, 24) as f32
}

/// Runs a lightweight YIN-style normalized autocorrelation pitch check over the 4x-decimated
/// mono ring buffer (covering `~75 Hz..1330 Hz` at `sr / 4`).
fn pitch_fx_detect_midi(st: &mut PitchFxSdram, sr: f32) {
    const WIN: usize = 64;
    let fs_d = sr * 0.25;
    let mut energy = 0.0f32;
    for k in 0..WIN {
        let s = st.decim[(st.d_idx.wrapping_sub(k)) & PITCH_DECIM_MASK];
        energy += s * s;
    }
    if energy < 0.004 {
        return;
    }
    let tau_min = ((fs_d / 1320.0) as usize).max(6);
    let tau_max = ((fs_d / 75.0) as usize).min(PITCH_DECIM_LEN - WIN - 2);
    let mut running_sum = 0.0f32;
    let mut best_tau = 0usize;
    let mut best_cmnd = 1.0f32;
    let mut prev_cmnd = 1.0f32;
    for tau in 1..=tau_max {
        let mut diff = 0.0f32;
        for k in (0..WIN).step_by(2) {
            let a = st.decim[(st.d_idx.wrapping_sub(k)) & PITCH_DECIM_MASK];
            let b = st.decim[(st.d_idx.wrapping_sub(k + tau)) & PITCH_DECIM_MASK];
            let e = a - b;
            diff += e * e;
        }
        running_sum += diff;
        let cmnd = if running_sum > 1e-6 {
            diff * (tau as f32) / running_sum
        } else {
            1.0
        };
        if tau >= tau_min {
            if cmnd < 0.16 && cmnd < best_cmnd {
                best_cmnd = cmnd;
                best_tau = tau;
                if prev_cmnd < cmnd && cmnd < 0.12 {
                    best_tau = tau - 1;
                    break;
                }
            } else if best_tau == 0 && cmnd < best_cmnd {
                best_cmnd = cmnd;
                best_tau = tau;
            }
        }
        prev_cmnd = cmnd;
    }
    if best_tau >= tau_min && best_cmnd < 0.35 {
        let freq = fs_d / best_tau as f32;
        let midi = (69.0 + 12.0 * log2_pos_fast(freq / 440.0)).clamp(36.0, 96.0);
        let midi_i = (midi + 0.5) as i8;
        if (midi_i - st.cand_midi).abs() <= 1 {
            st.cand_count = st.cand_count.saturating_add(1);
            if st.cand_count >= 2 {
                st.detected_midi = midi;
            }
        } else {
            st.cand_midi = midi_i;
            st.cand_count = 1;
        }
    }
}

impl FxLineMemory {
    #[cfg(target_os = "none")]
    pub const fn zeroed() -> Self {
        Self {
            delay_l: [[0.0; DELAY_BUF_LEN + RING_CACHE_STAGGER]; FX_BANKS],
            delay_r: [[0.0; DELAY_BUF_LEN + RING_CACHE_STAGGER]; FX_BANKS],
            rvb_predelay_l: [[0.0; RVB_PD_LEN + RING_CACHE_STAGGER]; FX_BANKS],
            rvb_predelay_r: [[0.0; RVB_PD_LEN + RING_CACHE_STAGGER]; FX_BANKS],
            rvb_fdn: [[[0.0; RVB_FDN_LEN + RING_CACHE_STAGGER]; 8]; FX_BANKS],
            rvb_shim_l: [[0.0; RVB_SHIM_LEN + RING_CACHE_STAGGER]; FX_BANKS],
            rvb_shim_r: [[0.0; RVB_SHIM_LEN + RING_CACHE_STAGGER]; FX_BANKS],
            ir_coeffs_rev: [0.0; MAX_IR_TAPS],
            ir_hist_l: [0.0; IR_HIST_LEN],
            ir_hist_r: [0.0; IR_HIST_LEN],
            ir_coeffs_rev_r: [0.0; MAX_IR_TAPS],
            ir_part_fft_r: [[0.0; IR_FFT_LEN]; IR_MAX_PARTS],
            cab_nam: NamA2LiteEngine::zeroed(),
            ir_b_coeffs_rev: [0.0; MAX_IR_TAPS],
            ir_b_hist: [0.0; IR_HIST_LEN],
            amp_mix_align_a_buf: [0.0; 256],
            amp_mix_align_buf: [0.0; 256],
            cab_delay_l: [0.0; CAB_DELAY_LEN],
            cab_delay_r: [0.0; CAB_DELAY_LEN],
            cab_room_er_l: [0.0; CAB_ROOM_BUF_LEN],
            _pad_cr0: [0.0; RING_CACHE_STAGGER],
            cab_room_er_r: [0.0; CAB_ROOM_BUF_LEN],
            _pad_cr1: [0.0; RING_CACHE_STAGGER],
            cab_room_fdn: [[0.0; CAB_ROOM_BUF_LEN + RING_CACHE_STAGGER]; 4],
            cab_baffle_l: [0.0; 256],
            cab_baffle_r: [0.0; 256],
            acoustic_sim: crate::acoustic_sim::AcousticSimState::new(),
            micro_doubler: crate::micro_doubler::MicroDoublerBuf::zeroed(),
            spillover: crate::spillover::SpilloverBuf::zeroed(),
            pitch_fx: PitchFxSdram::zeroed(),
        }
    }

    pub fn clear_cab_delay(&mut self) {
        self.cab_delay_l.fill(0.0);
        self.cab_delay_r.fill(0.0);
    }

    pub fn clear_cab_room(&mut self) {
        self.cab_room_er_l.fill(0.0);
        self.cab_room_er_r.fill(0.0);
        for b in &mut self.cab_room_fdn {
            b.fill(0.0);
        }
        self.cab_baffle_l.fill(0.0);
        self.cab_baffle_r.fill(0.0);
    }

    pub fn clear_cab_hist(&mut self) {
        self.ir_hist_l.fill(0.0);
        self.ir_hist_r.fill(0.0);
    }

    pub fn clear_amp_mix(&mut self) {
        self.ir_b_hist.fill(0.0);
        self.amp_mix_align_a_buf.fill(0.0);
        self.amp_mix_align_buf.fill(0.0);
    }

    pub fn clear_delay(&mut self) {
        for b in &mut self.delay_l {
            b.fill(0.0);
        }
        for b in &mut self.delay_r {
            b.fill(0.0);
        }
    }

    pub fn clear_reverb(&mut self) {
        for b in &mut self.rvb_predelay_l {
            b.fill(0.0);
        }
        for b in &mut self.rvb_predelay_r {
            b.fill(0.0);
        }
        for bank in &mut self.rvb_fdn {
            for b in bank {
                b.fill(0.0);
            }
        }
        for b in &mut self.rvb_shim_l {
            b.fill(0.0);
        }
        for b in &mut self.rvb_shim_r {
            b.fill(0.0);
        }
    }

    pub fn clear_all(&mut self) {
        self.clear_delay();
        self.clear_reverb();
        self.clear_amp_mix();
        self.clear_cab_hist();
        self.clear_cab_delay();
        self.acoustic_sim.reset();
        self.micro_doubler.clear();
        self.pitch_fx.clear();
    }
}

#[cfg(target_os = "none")]
struct SdramFxLines(core::cell::UnsafeCell<FxLineMemory>);
#[cfg(target_os = "none")]
unsafe impl Sync for SdramFxLines {}
#[cfg(target_os = "none")]
#[unsafe(link_section = ".sdram_bss")]
static SDRAM_FX_LINES: SdramFxLines =
    SdramFxLines(core::cell::UnsafeCell::new(FxLineMemory::zeroed()));

struct FxLinesHandle {
    #[cfg(not(target_os = "none"))]
    inner: Option<alloc::boxed::Box<FxLineMemory>>,
}

impl FxLinesHandle {
    const fn zeroed() -> Self {
        Self {
            #[cfg(not(target_os = "none"))]
            inner: None,
        }
    }

    #[inline]
    fn get_mut(&mut self) -> &mut FxLineMemory {
        #[cfg(target_os = "none")]
        {
            unsafe { &mut *SDRAM_FX_LINES.0.get() }
        }
        #[cfg(not(target_os = "none"))]
        {
            self.inner.get_or_insert_with(|| {
                let layout = core::alloc::Layout::new::<FxLineMemory>();
                let ptr = unsafe { alloc::alloc::alloc_zeroed(layout) as *mut FxLineMemory };
                if ptr.is_null() {
                    alloc::alloc::handle_alloc_error(layout);
                }
                unsafe { alloc::boxed::Box::from_raw(ptr) }
            })
        }
    }

    #[inline]
    fn try_get_mut(&mut self) -> Option<&mut FxLineMemory> {
        #[cfg(target_os = "none")]
        {
            Some(unsafe { &mut *SDRAM_FX_LINES.0.get() })
        }
        #[cfg(not(target_os = "none"))]
        {
            self.inner.as_deref_mut()
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct DspSlot {
    pub enabled: bool,
    pub effect_id: u32,
    pub params: [f32; crate::MAX_SLOT_PARAMS],
}

impl DspSlot {
    pub const fn zeroed() -> Self {
        Self {
            enabled: false,
            effect_id: 0,
            params: [0.0; crate::MAX_SLOT_PARAMS],
        }
    }
}

impl Default for DspSlot {
    fn default() -> Self {
        Self {
            enabled: false,
            effect_id: 0,
            params: [50.0; crate::MAX_SLOT_PARAMS],
        }
    }
}

/// Pure clean-room fixed-memory 12-slot stereo guitar signal processor + NAM + 2048-tap IR + Pro FDN/Delay/Mod.
/// Zero-initialized at link time (`.bss`, zero flash `.data` overhead) via `zeroed()`.
#[repr(C, align(32))]
pub struct DspEngine {
    pub order: [u8; BLOCK_COUNT],
    pub routes: [u8; BLOCK_COUNT], // 0=L+R, 1=L Only, 2=R Only
    pub slots: [DspSlot; BLOCK_COUNT],
    pub global_bypass: bool,
    pub no_cab_left: bool,
    pub no_cab_right: bool,
    pub sample_rate: u32,
    pub tempo_bpm: u16,
    pub input_peak: f32,
    pub input_block_peak: f32,
    pub raw_adc_peak: f32,
    pub raw_adc_peak_hold_ui: f32,
    pub raw_adc_peak_hold_host: f32,
    pub tuner_ext_input: bool,
    pub input_rms: f32,
    pub amp_in_peak: f32,
    pub amp_stage_peaks: [f32; 4],
    pub amp_out_peak: f32,
    pub output_peak: f32,
    pub output_clip: bool,
    pub usb_loop_send_peak: f32,
    pub usb_loop_return_peak: f32,
    pub usb_loop_send_clip_hold: u16,
    pub usb_loop_return_clip_hold: u16,
    usb_loop_send_gain_smooth: f32,
    usb_loop_return_gain_smooth: f32,
    /// When true, `apply_global_io_stereo` skips `output_vol` scaling so the wet DSP bus stays
    /// full-scale studio level for USB capture while firmware applies `out_trim` strictly to the DAC.
    pub skip_output_vol_in_dsp: bool,
    /// Per-slot live Dynamics Gain Reduction in dB (`-30.0..=0.0`); updated ONLY when `GR_METER_ACTIVE` is true.
    pub dynamics_gr_db: [f32; BLOCK_COUNT],
    pub blocks_processed: u32,
    pub measured_cpu_pct: f32,
    pub nam_frames: u32,
    pub nam_peak_l: f32,
    pub nam_peak_r: f32,
    pub nam_cycles: u32,
    pub cab_cycles: u32,
    pub isr_cycles: u32,
    pub wb_cycles: u32,
    pub ir_b_cycles: u32,
    pub reverb_cycles: u32,
    pub delay_cycles: u32,
    pub mod_cycles: u32,
    pub eq_cycles: u32,
    pub other_fx_cycles: u32,
    pub isr_peak_cycles: u32,
    pub overrun_skips: u16,
    pub cab_last_deduped: bool,
    pub cpu_mhz: u16,
    pub die_temp_c: i8,

    pub nam: NamA2LiteEngine,
    pub active_scene_nam_ptr: Option<*mut NamA2LiteEngine>,
    pub whitebox: WhiteboxEngine,
    pub cab_sim: WhiteboxCabEngine,
    pub cab_has_user_ir: bool,
    pub cab_is_stereo_ir: bool,
    pub cab_is_nam: bool,
    pub ir_taps: u16,
    pub ir_dyn_taps: u16,
    ir_dyn_hi_streak: u8,
    ir_dyn_lo_streak: u8,
    ir_dyn_prev_parts: u8,
    ir_fdl_head_l: u8,
    ir_fdl_head_r: u8,
    ir_fdl_r_synced: bool,
    ir_mono_streak: u8,
    ir_fft_ready: bool,
    ir_prev_in_l: [f32; IR_PART_LEN],
    ir_prev_in_r: [f32; IR_PART_LEN],

    pre_amp_tap_l: [f32; 64],
    pre_amp_tap_r: [f32; 64],
    pre_amp_tap_valid: bool,
    ir_b_prev_in: [f32; IR_PART_LEN],
    ir_b_fdl_head: u8,
    ir_b_fft_ready: bool,
    ir_b_lo: f32,
    ir_b_hi: f32,
    amp_mix_align_a_idx: usize,
    amp_mix_align_idx: usize,
    amp_mix_blend_smooth: f32,
    amp_mix_eq_lo: f32,
    amp_mix_eq_hi: f32,
    pub amp_mix_nam_guarded: bool,

    pub switch_fade_mode: u8,
    pub switch_fade_pos: u16,
    wah_pos_smooth: [f32; BLOCK_COUNT],

    comp_env_l: [f32; BLOCK_COUNT],
    comp_env_r: [f32; BLOCK_COUNT],
    comp_gain_smooth: [f32; BLOCK_COUNT],
    comp_sc_hp_l: [f32; BLOCK_COUNT],
    comp_sc_hp_r: [f32; BLOCK_COUNT],
    gate_env: [f32; BLOCK_COUNT],
    gate_gain: [f32; BLOCK_COUNT],
    gate_hold: [u32; BLOCK_COUNT],
    gate_open: [bool; BLOCK_COUNT],
    wah_lp_l: [f32; BLOCK_COUNT],
    wah_lp_r: [f32; BLOCK_COUNT],
    wah_bp_l: [f32; BLOCK_COUNT],
    wah_bp_r: [f32; BLOCK_COUNT],
    cab_lp_l: [f32; BLOCK_COUNT],
    cab_lp_r: [f32; BLOCK_COUNT],
    eq_low_l: [f32; BLOCK_COUNT],
    eq_low_r: [f32; BLOCK_COUNT],
    eq_hi_l: [f32; BLOCK_COUNT],
    eq_hi_r: [f32; BLOCK_COUNT],
    eq_state: [SlotEqState; BLOCK_COUNT],
    nam_pre_smooth: f32,
    nam_post_smooth: f32,
    nam_smooth_init: bool,
    nam_b_pre_smooth: f32,
    nam_b_post_smooth: f32,
    nam_b_smooth_init: bool,
    nam_ood_env: [f32; 7],
    nam_power_l: PowerAmpTransformer,
    nam_power_r: PowerAmpTransformer,
    nam_b_power_l: PowerAmpTransformer,
    nam_b_power_r: PowerAmpTransformer,
    nam_ts_l: [BiquadState; 3],
    nam_ts_r: [BiquadState; 3],
    nam_b_ts_l: [BiquadState; 3],
    nam_b_ts_r: [BiquadState; 3],
    amp_mix_a_nam_ts: [BiquadState; 3],
    amp_mix_nam_ts: [BiquadState; 3],
    nam_ts_cache_key: [[u32; 4]; 6],
    nam_ts_cache_coeffs: [[[f32; 5]; 3]; 6],
    prev_in_l: [f32; BLOCK_COUNT],
    prev_in_r: [f32; BLOCK_COUNT],
    dc_in_l: [f32; BLOCK_COUNT],
    dc_in_r: [f32; BLOCK_COUNT],
    dc_out_l: [f32; BLOCK_COUNT],
    dc_out_r: [f32; BLOCK_COUNT],
    cab_lo_l: f32,
    cab_lo_r: f32,
    cab_hi_l: f32,
    cab_hi_r: f32,
    cab_delay_idx: usize,
    dst_aux_l: [DstAuxCh; BLOCK_COUNT],
    dst_aux_r: [DstAuxCh; BLOCK_COUNT],
    vol_smooth: [f32; BLOCK_COUNT],
    geq_l: [BiquadState; 6],
    geq_r: [BiquadState; 6],
    geq_cached_key: [u32; 16],
    geq_cached_coeffs: [[f32; 5]; 6],
    geq_cached_mask: u8,
    geq_cleared: bool,

    delay_tap_smooth: [f32; FX_BANKS],
    delay_tap_target: [f32; FX_BANKS],
    delay_tap_alt: [f32; FX_BANKS],
    delay_xfade: [f32; FX_BANKS],
    delay_tap_r_smooth: [f32; FX_BANKS],
    delay_tap_r_target: [f32; FX_BANKS],
    delay_tap_r_alt: [f32; FX_BANKS],
    delay_xfade_r: [f32; FX_BANKS],
    delay_lfo_phase: [f32; FX_BANKS],
    delay_flutter_phase: [f32; FX_BANKS],
    delay_hpf_l: [f32; FX_BANKS],
    delay_hpf_r: [f32; FX_BANKS],
    delay_lpf_l: [f32; FX_BANKS],
    delay_lpf_r: [f32; FX_BANKS],
    delay_mix_smooth: [f32; FX_BANKS],
    delay_fb_smooth: [f32; FX_BANKS],
    delay_tail_energy: [f32; FX_BANKS],
    delay_idx: [usize; FX_BANKS],
    dly_duck_env: [f32; FX_BANKS],
    dly_ep3_hp_l: [f32; FX_BANKS],
    dly_ep3_hp_r: [f32; FX_BANKS],

    rvb_pd_idx: [usize; FX_BANKS],
    rvb_diff_idx: [[usize; 4]; FX_BANKS],
    rvb_fdn_idx: [[usize; 8]; FX_BANKS],
    rvb_shim_idx: [usize; FX_BANKS],
    rvb_pd_smooth: [f32; FX_BANKS],
    rvb_lfo_phase: [f32; FX_BANKS],
    rvb_shim_phase: [f32; FX_BANKS],
    rvb_shim_phase2: [f32; FX_BANKS],
    rvb_damp_lp: [[f32; 8]; FX_BANKS],
    rvb_locut_l: [f32; FX_BANKS],
    rvb_locut_r: [f32; FX_BANKS],
    rvb_hicut_l: [f32; FX_BANKS],
    rvb_hicut_r: [f32; FX_BANKS],
    rvb_dc_x_l: [f32; FX_BANKS],
    rvb_dc_y_l: [f32; FX_BANKS],
    rvb_dc_x_r: [f32; FX_BANKS],
    rvb_dc_y_r: [f32; FX_BANKS],
    rvb_shim_lp_l: [f32; FX_BANKS],
    rvb_shim_lp_r: [f32; FX_BANKS],
    rvb_shim_dc_x_l: [f32; FX_BANKS],
    rvb_shim_dc_y_l: [f32; FX_BANKS],
    rvb_shim_dc_x_r: [f32; FX_BANKS],
    rvb_shim_dc_y_r: [f32; FX_BANKS],
    rvb_g_smooth: [f32; FX_BANKS],
    rvb_shim_smooth: [f32; FX_BANKS],
    rvb_damp_smooth: [f32; FX_BANKS],
    rvb_wet_smooth: [f32; FX_BANKS],
    rvb_dry_smooth: [f32; FX_BANKS],
    rvb_tail_energy: [f32; FX_BANKS],
    rvb_rt60_key: [u64; FX_BANKS],
    rvb_fdn_lens: [[usize; 8]; FX_BANKS],
    rvb_fdn_lens_f32: [[f32; 8]; FX_BANKS],
    rvb_g_rt60: [[f32; 8]; FX_BANKS],

    mod_phase: [f32; BLOCK_COUNT],
    mod_phase2: [f32; FX_BANKS],
    mod_idx: [usize; FX_BANKS],
    mod_lpf_l: [f32; FX_BANKS],
    mod_lpf_r: [f32; FX_BANKS],
    mod_hp_l: [f32; FX_BANKS],
    mod_hp_r: [f32; FX_BANKS],
    phaser_ap_l: [[f32; 8]; FX_BANKS],
    phaser_ap_r: [[f32; 8]; FX_BANKS],
    phaser_fb_l: [f32; FX_BANKS],
    phaser_fb_r: [f32; FX_BANKS],
    rotary_horn_hz: [f32; FX_BANKS],
    rotary_drum_hz: [f32; FX_BANKS],
    rotary_drum_phase: [f32; FX_BANKS],
    mod_mix_smooth: [f32; FX_BANKS],
    mod_rate_smooth: [f32; FX_BANKS],
    mod_depth_smooth: [f32; FX_BANKS],
    wham_phase: [f32; FX_BANKS],
    wham_d0: [f32; FX_BANKS],
    wham_d1: [f32; FX_BANKS],
    wham_pedal_smooth: [f32; FX_BANKS],
    wham_mix_smooth: [f32; FX_BANKS],
    wham_lpf_l: [f32; FX_BANKS],
    wham_lpf_r: [f32; FX_BANKS],
    wham_aa_l: [BiquadState; FX_BANKS],
    wham_aa_r: [BiquadState; FX_BANKS],

    pub drum_engine: crate::drums::DrumEngine,
    pub micro_doubler_st: crate::micro_doubler::MicroDoublerState,
    pub spillover_st: crate::spillover::SpilloverEngine,
    pub spillover_enabled: bool,
    tuner_idx: usize,
    #[cfg(not(target_os = "none"))]
    tuner_buf: [f32; TUNER_RING_LEN],
    fx_lines: FxLinesHandle,
    hot_lines: HotFxLinesHandle,
    midi_smooth_active: [[bool; crate::MAX_SLOT_PARAMS]; BLOCK_COUNT],
    midi_smooth_target: [[f32; crate::MAX_SLOT_PARAMS]; BLOCK_COUNT],
    midi_smooth_any: bool,
    pub scene_ramp_pos: u16,
    scene_ramp_armed: bool,
    scene_ramp_hold_l: f32,
    scene_ramp_hold_r: f32,
    scene_ramp_delta_l: f32,
    scene_ramp_delta_r: f32,
    poly_drop: PolyDropState,
    #[cfg(target_os = "none")]
    user_fx_ptr: usize,
    #[cfg(not(target_os = "none"))]
    user_fx_host: Option<alloc::boxed::Box<crate::user_fx::UserFxBank>>,
}

pub const TUNER_RING_LEN: usize = 4096;
const TUNER_RING_MASK: usize = TUNER_RING_LEN - 1;
pub const TUNER_DEC4_LEN: usize = TUNER_RING_LEN / 4; // 1024 (~85.3 ms @ 48 kHz -> covers B0 30.87 Hz)

#[cfg(target_os = "none")]
struct SdramTunerBuf(core::cell::UnsafeCell<[f32; TUNER_RING_LEN]>);
#[cfg(target_os = "none")]
unsafe impl Sync for SdramTunerBuf {}
#[cfg(target_os = "none")]
#[unsafe(link_section = ".sdram_bss")]
static SDRAM_TUNER_BUF: SdramTunerBuf =
    SdramTunerBuf(core::cell::UnsafeCell::new([0.0; TUNER_RING_LEN]));

pub const POLY_DROP_BUF_LEN: usize = 4096;
const POLY_DROP_BUF_MASK: usize = POLY_DROP_BUF_LEN - 1;

#[cfg(target_os = "none")]
struct SdramPolyDropBuf(core::cell::UnsafeCell<[f32; POLY_DROP_BUF_LEN]>);
#[cfg(target_os = "none")]
unsafe impl Sync for SdramPolyDropBuf {}
#[cfg(target_os = "none")]
#[unsafe(link_section = ".sdram_bss")]
static SDRAM_POLY_DROP_BUF: SdramPolyDropBuf =
    SdramPolyDropBuf(core::cell::UnsafeCell::new([0.0f32; POLY_DROP_BUF_LEN]));

struct PolyDropState {
    write_idx: usize,
    phase: f32,
    d0: f32,
    d1: f32,
    fast_env: f32,
    slow_env: f32,
    smooth_mix: f32,
    smooth_level: f32,
    last_tracking: u8,
    dc_x: f32,
    dc_y: f32,
    #[cfg(not(target_os = "none"))]
    buf: Option<alloc::boxed::Box<[f32; POLY_DROP_BUF_LEN]>>,
}

impl PolyDropState {
    const fn zeroed() -> Self {
        Self {
            write_idx: 0,
            phase: 0.0,
            d0: 0.0,
            d1: 0.0,
            fast_env: 0.0,
            slow_env: 0.0,
            smooth_mix: -1.0,
            smooth_level: -1.0,
            last_tracking: 0,
            dc_x: 0.0,
            dc_y: 0.0,
            #[cfg(not(target_os = "none"))]
            buf: None,
        }
    }

    #[inline(always)]
    fn buf_mut(&mut self) -> &mut [f32; POLY_DROP_BUF_LEN] {
        #[cfg(target_os = "none")]
        unsafe {
            &mut *SDRAM_POLY_DROP_BUF.0.get()
        }
        #[cfg(not(target_os = "none"))]
        {
            self.buf
                .get_or_insert_with(|| alloc::boxed::Box::new([0.0f32; POLY_DROP_BUF_LEN]))
        }
    }
}

/// Reads fractional delay `delay` samples behind `write_idx` using linear interpolation.
#[inline(always)]
fn poly_drop_read_frac(buf: &[f32; POLY_DROP_BUF_LEN], write_idx: usize, delay: f32) -> f32 {
    let d = delay.clamp(2.0, (POLY_DROP_BUF_LEN - 4) as f32);
    let d_int = d as u32 as usize;
    let frac = d - (d_int as f32);
    let p0 = (write_idx + POLY_DROP_BUF_LEN - d_int) & POLY_DROP_BUF_MASK;
    let p1 = (p0 + POLY_DROP_BUF_MASK) & POLY_DROP_BUF_MASK;
    let s0 = buf[p0];
    let s1 = buf[p1];
    fma_f32(s1 - s0, frac, s0)
}

/// Pitch-synchronous WSOLA autocorrelation splice finder for `Poly Drop` (uses `f32::mul_add`).
#[inline(never)]
fn poly_drop_best_delay(
    buf: &[f32; POLY_DROP_BUF_LEN],
    write_idx: usize,
    ref_delay: f32,
    base_d: f32,
    search_len: usize,
) -> f32 {
    let max_d = (POLY_DROP_BUF_LEN - 96) as f32;
    let base_i = (base_d.clamp(64.0, max_d - search_len as f32)) as usize;
    let ref_i = (ref_delay.clamp(64.0, max_d - 64.0)) as usize;
    let mut ref_taps = [0.0f32; 24];
    let mut ref_energy = 0.0f32;
    for (m, tap) in ref_taps.iter_mut().enumerate() {
        let pos = (write_idx + POLY_DROP_BUF_LEN - (ref_i + (m << 1))) & POLY_DROP_BUF_MASK;
        let v = buf[pos];
        *tap = v;
        ref_energy = fma_f32(v, v, ref_energy);
    }
    if ref_energy < 1e-8 {
        return (base_d + (search_len as f32) * 0.5).clamp(64.0, max_d);
    }
    // Coarse scan every 4 samples (12 taps)
    let mut best_k = 0usize;
    let mut best_score = f32::MAX;
    let mut k = 0usize;
    while k <= search_len {
        let cand_i = base_i + k;
        let mut ssd = 0.0f32;
        let mut m = 0usize;
        while m < 24 {
            let pos = (write_idx + POLY_DROP_BUF_LEN - (cand_i + (m << 1))) & POLY_DROP_BUF_MASK;
            let diff = ref_taps[m] - buf[pos];
            ssd = fma_f32(diff, diff, ssd);
            m += 2;
        }
        if ssd < best_score {
            best_score = ssd;
            best_k = k;
        }
        k += 4;
    }
    // Fine scan (+/-3 samples, all 24 taps)
    let k_lo = best_k.saturating_sub(3);
    let k_hi = (best_k + 3).min(search_len);
    let mut fine_k = best_k;
    let mut fine_best = f32::MAX;
    for kk in k_lo..=k_hi {
        let cand_i = base_i + kk;
        let mut ssd = 0.0f32;
        for (m, &rt) in ref_taps.iter().enumerate() {
            let pos = (write_idx + POLY_DROP_BUF_LEN - (cand_i + (m << 1))) & POLY_DROP_BUF_MASK;
            let diff = rt - buf[pos];
            ssd = fma_f32(diff, diff, ssd);
        }
        if ssd < fine_best {
            fine_best = ssd;
            fine_k = kk;
        }
    }
    ((base_i + fine_k) as f32).clamp(64.0, max_d)
}

unsafe impl Send for DspEngine {}
unsafe impl Sync for DspEngine {}

impl Default for DspEngine {
    fn default() -> Self {
        Self::new()
    }
}

impl DspEngine {
    /// All-zero `const` constructor so static firmware instances reside strictly in `.bss`.
    pub const fn zeroed() -> Self {
        Self {
            order: [0; BLOCK_COUNT],
            routes: [0; BLOCK_COUNT],
            slots: [DspSlot::zeroed(); BLOCK_COUNT],
            global_bypass: false,
            no_cab_left: false,
            no_cab_right: false,
            sample_rate: 0,
            tempo_bpm: 120,
            input_peak: 0.0,
            input_block_peak: 0.0,
            raw_adc_peak: 0.0,
            raw_adc_peak_hold_ui: 0.0,
            raw_adc_peak_hold_host: 0.0,
            tuner_ext_input: false,
            input_rms: 0.0,
            amp_in_peak: 0.0,
            amp_stage_peaks: [0.0; 4],
            amp_out_peak: 0.0,
            output_peak: 0.0,
            output_clip: false,
            usb_loop_send_peak: 0.0,
            usb_loop_return_peak: 0.0,
            usb_loop_send_clip_hold: 0,
            usb_loop_return_clip_hold: 0,
            usb_loop_send_gain_smooth: 1.0,
            usb_loop_return_gain_smooth: 1.0,
            skip_output_vol_in_dsp: false,
            dynamics_gr_db: [0.0; BLOCK_COUNT],
            blocks_processed: 0,
            measured_cpu_pct: 0.0,
            nam_frames: 0,
            nam_peak_l: 0.0,
            nam_peak_r: 0.0,
            nam_cycles: 0,
            cab_cycles: 0,
            isr_cycles: 0,
            wb_cycles: 0,
            ir_b_cycles: 0,
            reverb_cycles: 0,
            delay_cycles: 0,
            mod_cycles: 0,
            eq_cycles: 0,
            other_fx_cycles: 0,
            isr_peak_cycles: 0,
            overrun_skips: 0,
            cab_last_deduped: false,
            cpu_mhz: 600,
            die_temp_c: 0,
            nam: NamA2LiteEngine::zeroed(),
            active_scene_nam_ptr: None,
            whitebox: WhiteboxEngine::zeroed(),
            cab_sim: WhiteboxCabEngine::zeroed(),
            cab_has_user_ir: false,
            cab_is_stereo_ir: false,
            cab_is_nam: false,
            ir_taps: 0,
            ir_dyn_taps: 0,
            ir_dyn_hi_streak: 0,
            ir_dyn_lo_streak: 0,
            ir_dyn_prev_parts: 0,
            ir_fdl_head_l: 0,
            ir_fdl_head_r: 0,
            ir_fdl_r_synced: false,
            ir_mono_streak: 0,
            ir_fft_ready: false,
            ir_prev_in_l: [0.0; IR_PART_LEN],
            ir_prev_in_r: [0.0; IR_PART_LEN],
            pre_amp_tap_l: [0.0; 64],
            pre_amp_tap_r: [0.0; 64],
            pre_amp_tap_valid: false,
            ir_b_prev_in: [0.0; IR_PART_LEN],
            ir_b_fdl_head: 0,
            ir_b_fft_ready: false,
            ir_b_lo: 0.0,
            ir_b_hi: 0.0,
            amp_mix_align_a_idx: 0,
            amp_mix_align_idx: 0,
            amp_mix_blend_smooth: -1.0,
            amp_mix_eq_lo: 0.0,
            amp_mix_eq_hi: 0.0,
            amp_mix_nam_guarded: false,
            switch_fade_mode: 0,
            switch_fade_pos: 0,
            wah_pos_smooth: [-1.0; BLOCK_COUNT],
            comp_env_l: [0.0; BLOCK_COUNT],
            comp_env_r: [0.0; BLOCK_COUNT],
            comp_gain_smooth: [1.0; BLOCK_COUNT],
            comp_sc_hp_l: [0.0; BLOCK_COUNT],
            comp_sc_hp_r: [0.0; BLOCK_COUNT],
            gate_env: [0.0; BLOCK_COUNT],
            gate_gain: [1.0; BLOCK_COUNT],
            gate_hold: [0; BLOCK_COUNT],
            gate_open: [false; BLOCK_COUNT],
            wah_lp_l: [0.0; BLOCK_COUNT],
            wah_lp_r: [0.0; BLOCK_COUNT],
            wah_bp_l: [0.0; BLOCK_COUNT],
            wah_bp_r: [0.0; BLOCK_COUNT],
            cab_lp_l: [0.0; BLOCK_COUNT],
            cab_lp_r: [0.0; BLOCK_COUNT],
            eq_low_l: [0.0; BLOCK_COUNT],
            eq_low_r: [0.0; BLOCK_COUNT],
            eq_hi_l: [0.0; BLOCK_COUNT],
            eq_hi_r: [0.0; BLOCK_COUNT],
            eq_state: [SlotEqState::zeroed(); BLOCK_COUNT],
            nam_pre_smooth: 0.0,
            nam_post_smooth: 0.0,
            nam_smooth_init: false,
            nam_b_pre_smooth: 0.0,
            nam_b_post_smooth: 0.0,
            nam_b_smooth_init: false,
            nam_ood_env: [0.0; 7],
            nam_power_l: PowerAmpTransformer::zeroed(),
            nam_power_r: PowerAmpTransformer::zeroed(),
            nam_b_power_l: PowerAmpTransformer::zeroed(),
            nam_b_power_r: PowerAmpTransformer::zeroed(),
            nam_ts_l: [BiquadState::zeroed(); 3],
            nam_ts_r: [BiquadState::zeroed(); 3],
            nam_b_ts_l: [BiquadState::zeroed(); 3],
            nam_b_ts_r: [BiquadState::zeroed(); 3],
            amp_mix_a_nam_ts: [BiquadState::zeroed(); 3],
            amp_mix_nam_ts: [BiquadState::zeroed(); 3],
            nam_ts_cache_key: [[0; 4]; 6],
            nam_ts_cache_coeffs: [[[1.0, 0.0, 0.0, 0.0, 0.0]; 3]; 6],
            prev_in_l: [0.0; BLOCK_COUNT],
            prev_in_r: [0.0; BLOCK_COUNT],
            dc_in_l: [0.0; BLOCK_COUNT],
            dc_in_r: [0.0; BLOCK_COUNT],
            dc_out_l: [0.0; BLOCK_COUNT],
            dc_out_r: [0.0; BLOCK_COUNT],
            cab_lo_l: 0.0,
            cab_lo_r: 0.0,
            cab_hi_l: 0.0,
            cab_hi_r: 0.0,
            cab_delay_idx: 0,
            dst_aux_l: [DstAuxCh::zeroed(); BLOCK_COUNT],
            dst_aux_r: [DstAuxCh::zeroed(); BLOCK_COUNT],
            vol_smooth: [0.0; BLOCK_COUNT],
            geq_l: [BiquadState::zeroed(); 6],
            geq_r: [BiquadState::zeroed(); 6],
            geq_cached_key: [0; 16],
            geq_cached_coeffs: [[1.0, 0.0, 0.0, 0.0, 0.0]; 6],
            geq_cached_mask: 0,
            geq_cleared: true,
            delay_tap_smooth: [0.0; FX_BANKS],
            delay_tap_target: [0.0; FX_BANKS],
            delay_tap_alt: [0.0; FX_BANKS],
            delay_xfade: [1.0; FX_BANKS],
            delay_tap_r_smooth: [0.0; FX_BANKS],
            delay_tap_r_target: [0.0; FX_BANKS],
            delay_tap_r_alt: [0.0; FX_BANKS],
            delay_xfade_r: [1.0; FX_BANKS],
            delay_lfo_phase: [0.0; FX_BANKS],
            delay_flutter_phase: [0.0; FX_BANKS],
            delay_hpf_l: [0.0; FX_BANKS],
            delay_hpf_r: [0.0; FX_BANKS],
            delay_lpf_l: [0.0; FX_BANKS],
            delay_lpf_r: [0.0; FX_BANKS],
            delay_mix_smooth: [0.0; FX_BANKS],
            delay_fb_smooth: [0.0; FX_BANKS],
            delay_tail_energy: [0.0; FX_BANKS],
            delay_idx: [0; FX_BANKS],
            dly_duck_env: [0.0; FX_BANKS],
            dly_ep3_hp_l: [0.0; FX_BANKS],
            dly_ep3_hp_r: [0.0; FX_BANKS],
            rvb_pd_idx: [0; FX_BANKS],
            rvb_diff_idx: [[0; 4]; FX_BANKS],
            rvb_fdn_idx: [[0; 8]; FX_BANKS],
            rvb_shim_idx: [0; FX_BANKS],
            rvb_pd_smooth: [-1.0; FX_BANKS],
            rvb_lfo_phase: [0.0; FX_BANKS],
            rvb_shim_phase: [0.0; FX_BANKS],
            rvb_shim_phase2: [0.0; FX_BANKS],
            rvb_damp_lp: [[0.0; 8]; FX_BANKS],
            rvb_locut_l: [0.0; FX_BANKS],
            rvb_locut_r: [0.0; FX_BANKS],
            rvb_hicut_l: [0.0; FX_BANKS],
            rvb_hicut_r: [0.0; FX_BANKS],
            rvb_dc_x_l: [0.0; FX_BANKS],
            rvb_dc_y_l: [0.0; FX_BANKS],
            rvb_dc_x_r: [0.0; FX_BANKS],
            rvb_dc_y_r: [0.0; FX_BANKS],
            rvb_shim_lp_l: [0.0; FX_BANKS],
            rvb_shim_lp_r: [0.0; FX_BANKS],
            rvb_shim_dc_x_l: [0.0; FX_BANKS],
            rvb_shim_dc_y_l: [0.0; FX_BANKS],
            rvb_shim_dc_x_r: [0.0; FX_BANKS],
            rvb_shim_dc_y_r: [0.0; FX_BANKS],
            rvb_g_smooth: [-1.0; FX_BANKS],
            rvb_shim_smooth: [-1.0; FX_BANKS],
            rvb_damp_smooth: [-1.0; FX_BANKS],
            rvb_wet_smooth: [-1.0; FX_BANKS],
            rvb_dry_smooth: [-1.0; FX_BANKS],
            rvb_tail_energy: [0.0; FX_BANKS],
            rvb_rt60_key: [0; FX_BANKS],
            rvb_fdn_lens: [[0; 8]; FX_BANKS],
            rvb_fdn_lens_f32: [[0.0; 8]; FX_BANKS],
            rvb_g_rt60: [[0.0; 8]; FX_BANKS],
            mod_phase: [0.0; BLOCK_COUNT],
            mod_phase2: [0.0; FX_BANKS],
            mod_idx: [0; FX_BANKS],
            mod_lpf_l: [0.0; FX_BANKS],
            mod_lpf_r: [0.0; FX_BANKS],
            mod_hp_l: [0.0; FX_BANKS],
            mod_hp_r: [0.0; FX_BANKS],
            phaser_ap_l: [[0.0; 8]; FX_BANKS],
            phaser_ap_r: [[0.0; 8]; FX_BANKS],
            phaser_fb_l: [0.0; FX_BANKS],
            phaser_fb_r: [0.0; FX_BANKS],
            rotary_horn_hz: [0.8; FX_BANKS],
            rotary_drum_hz: [0.6; FX_BANKS],
            rotary_drum_phase: [0.0; FX_BANKS],
            mod_mix_smooth: [-1.0; FX_BANKS],
            mod_rate_smooth: [-1.0; FX_BANKS],
            mod_depth_smooth: [-1.0; FX_BANKS],
            wham_phase: [0.0; FX_BANKS],
            wham_d0: [0.0; FX_BANKS],
            wham_d1: [0.0; FX_BANKS],
            wham_pedal_smooth: [-1.0; FX_BANKS],
            wham_mix_smooth: [-1.0; FX_BANKS],
            wham_lpf_l: [0.0; FX_BANKS],
            wham_lpf_r: [0.0; FX_BANKS],
            wham_aa_l: [BiquadState::zeroed(); FX_BANKS],
            wham_aa_r: [BiquadState::zeroed(); FX_BANKS],
            drum_engine: crate::drums::DrumEngine::new(),
            micro_doubler_st: crate::micro_doubler::MicroDoublerState::new(),
            spillover_st: crate::spillover::SpilloverEngine::new(),
            spillover_enabled: false,
            tuner_idx: 0,
            #[cfg(not(target_os = "none"))]
            tuner_buf: [0.0; TUNER_RING_LEN],
            fx_lines: FxLinesHandle::zeroed(),
            hot_lines: HotFxLinesHandle::zeroed(),
            midi_smooth_active: [[false; crate::MAX_SLOT_PARAMS]; BLOCK_COUNT],
            midi_smooth_target: [[0.0; crate::MAX_SLOT_PARAMS]; BLOCK_COUNT],
            midi_smooth_any: false,
            scene_ramp_pos: 0,
            scene_ramp_armed: false,
            scene_ramp_hold_l: 0.0,
            scene_ramp_hold_r: 0.0,
            scene_ramp_delta_l: 0.0,
            scene_ramp_delta_r: 0.0,
            poly_drop: PolyDropState::zeroed(),
            #[cfg(target_os = "none")]
            user_fx_ptr: 0,
            #[cfg(not(target_os = "none"))]
            user_fx_host: None,
        }
    }

    /// Returns `true` while the `USB FX Loop` Send peak-hold CLIP indicator (`>= -0.5 dBFS`) is latched.
    #[inline]
    pub fn usb_loop_send_clip(&self) -> bool {
        self.usb_loop_send_clip_hold > 0
    }

    /// Returns `true` while the `USB FX Loop` Return peak-hold CLIP indicator (`>= -0.5 dBFS`) is latched.
    #[inline]
    pub fn usb_loop_return_clip(&self) -> bool {
        self.usb_loop_return_clip_hold > 0
    }

    /// Attaches the `.sdram_bss` `UserFxBank` storage on bare-metal firmware (`0 B` DTCM/OCRAM).
    #[cfg(target_os = "none")]
    pub unsafe fn attach_user_fx_bank(&mut self, bank: &mut crate::user_fx::UserFxBank) {
        self.user_fx_ptr = (bank as *mut crate::user_fx::UserFxBank) as usize;
    }

    /// Returns a read-only reference to the attached/allocated `UserFxBank` if present.
    pub fn user_fx_bank_ref(&self) -> Option<&crate::user_fx::UserFxBank> {
        #[cfg(target_os = "none")]
        {
            if self.user_fx_ptr == 0 {
                None
            } else {
                Some(unsafe { &*(self.user_fx_ptr as *const crate::user_fx::UserFxBank) })
            }
        }
        #[cfg(not(target_os = "none"))]
        {
            self.user_fx_host.as_deref()
        }
    }

    /// Returns a mutable reference to the attached/allocated `UserFxBank` if present.
    pub fn user_fx_bank_mut(&mut self) -> Option<&mut crate::user_fx::UserFxBank> {
        #[cfg(target_os = "none")]
        {
            if self.user_fx_ptr == 0 {
                None
            } else {
                Some(unsafe { &mut *(self.user_fx_ptr as *mut crate::user_fx::UserFxBank) })
            }
        }
        #[cfg(not(target_os = "none"))]
        {
            self.user_fx_host.as_deref_mut()
        }
    }

    /// Ensures the host-side `UserFxBank` is heap-allocated (no-op on bare metal).
    pub fn ensure_user_fx_bank(&mut self) -> Option<&mut crate::user_fx::UserFxBank> {
        #[cfg(not(target_os = "none"))]
        {
            if self.user_fx_host.is_none() {
                self.user_fx_host = Some(alloc::boxed::Box::new(crate::user_fx::UserFxBank::zeroed()));
            }
        }
        self.user_fx_bank_mut()
    }

    pub fn new() -> Self {
        let mut engine = Self::zeroed();
        engine.reset_defaults();
        engine
    }

    /// Initializes clean, calibrated GP-150 12-slot factory signal chain at boot (no unintended clipping).
    pub fn reset_defaults(&mut self) {
        self.slots = [DspSlot::default(); BLOCK_COUNT];
        for (i, slot) in self.slots.iter_mut().enumerate() {
            let id = default_effect_id_for_category(i);
            slot.effect_id = id;
            slot.params = crate::default_params_for_effect(id, i);
        }
        // Clean Cali Double Amp (4) + Cab IR (6) + subtle Room Reverb (10) + Master Volume (11).
        for &active in &[4usize, 6, 10, 11] {
            self.slots[active].enabled = true;
        }
        self.comp_gain_smooth.fill(1.0);
        self.comp_sc_hp_l.fill(0.0);
        self.comp_sc_hp_r.fill(0.0);
        self.gate_env.fill(0.0);
        self.gate_gain.fill(1.0);
        self.gate_hold.fill(0);
        self.gate_open.fill(false);
        self.poly_drop.d0 = 0.0;
        self.poly_drop.d1 = 0.0;
        self.poly_drop.smooth_mix = -1.0;
        self.poly_drop.smooth_level = -1.0;
        self.poly_drop.dc_x = 0.0;
        self.poly_drop.dc_y = 0.0;
        self.poly_drop.buf_mut().fill(0.0);
        self.nam_pre_smooth = 1.0;
        self.nam_post_smooth = 1.0;
        self.nam_smooth_init = false;
        self.nam_b_pre_smooth = 1.0;
        self.nam_b_post_smooth = 1.0;
        self.nam_b_smooth_init = false;
        self.nam_ood_env = [0.0; 7];
        self.amp_mix_blend_smooth = -1.0;
        self.usb_loop_send_peak = 0.0;
        self.usb_loop_return_peak = 0.0;
        self.usb_loop_send_clip_hold = 0;
        self.usb_loop_return_clip_hold = 0;
        self.usb_loop_send_gain_smooth = 1.0;
        self.usb_loop_return_gain_smooth = 1.0;
        self.rvb_g_smooth = [-1.0; FX_BANKS];
        self.rvb_shim_smooth = [-1.0; FX_BANKS];
        self.rvb_damp_smooth = [-1.0; FX_BANKS];
        self.rvb_wet_smooth = [-1.0; FX_BANKS];
        self.rvb_dry_smooth = [-1.0; FX_BANKS];
        self.cab_sim = WhiteboxCabEngine::zeroed();
        self.cpu_mhz = 600;
        self.nam_power_l.clear();
        self.nam_power_r.clear();
        self.nam_b_power_l.clear();
        self.nam_b_power_r.clear();
        self.nam_b_ts_l = [BiquadState::zeroed(); 3];
        self.nam_b_ts_r = [BiquadState::zeroed(); 3];
        self.delay_xfade = [1.0; FX_BANKS];
        self.delay_tap_r_smooth = [0.0; FX_BANKS];
        self.delay_tap_r_target = [0.0; FX_BANKS];
        self.delay_tap_r_alt = [0.0; FX_BANKS];
        self.delay_xfade_r = [1.0; FX_BANKS];
        self.rvb_pd_smooth = [-1.0; FX_BANKS];
        self.switch_fade_mode = 0;
        self.switch_fade_pos = 0;
        self.wah_pos_smooth = [-1.0; BLOCK_COUNT];
        self.rotary_horn_hz = [0.8; FX_BANKS];
        self.rotary_drum_hz = [0.6; FX_BANKS];
        self.mod_mix_smooth = [-1.0; FX_BANKS];
        self.mod_rate_smooth = [-1.0; FX_BANKS];
        self.mod_depth_smooth = [-1.0; FX_BANKS];
        self.wham_pedal_smooth = [-1.0; FX_BANKS];
        self.wham_mix_smooth = [-1.0; FX_BANKS];
        self.micro_doubler_st = crate::micro_doubler::MicroDoublerState::new();
        self.spillover_st = crate::spillover::SpilloverEngine::new();
        self.spillover_enabled = false;
        self.vol_smooth.fill((75.0f32 / 100.0) * 1.4);

        for (i, dst) in self.order.iter_mut().enumerate() {
            *dst = i as u8;
        }
        self.routes = [0; BLOCK_COUNT];
        self.global_bypass = false;
        self.sample_rate = SAMPLE_RATE;
        self.tempo_bpm = 120;
        self.ir_taps = IR_TAPS as u16;
        self.ir_dyn_taps = IR_TAPS as u16;
        self.drum_engine.reset(self.sample_rate);
        self.nam.load_clean_tube_default();
        self.whitebox.load_spec(WhiteboxSpec::preset(0));
        self.load_default_ir();
        self.load_cab_b_default_ir();
    }

    /// Returns `true` if all non-zero `.ocram_bss` smoother/cache sentinel defaults are initialized.
    pub fn ocram_bss_sentinels_ok(&self) -> bool {
        self.amp_mix_blend_smooth == -1.0
            && self.rvb_g_smooth == [-1.0; FX_BANKS]
            && self.rvb_shim_smooth == [-1.0; FX_BANKS]
            && self.rvb_damp_smooth == [-1.0; FX_BANKS]
            && self.rvb_wet_smooth == [-1.0; FX_BANKS]
            && self.rvb_dry_smooth == [-1.0; FX_BANKS]
            && self.wham_pedal_smooth == [-1.0; FX_BANKS]
            && self.wham_mix_smooth == [-1.0; FX_BANKS]
            && self.cab_sim.cached_key() == u64::MAX
            && self.cpu_mhz == 600
    }

    /// Returns mutable access to the dedicated OCRAM-backed NAM Branch B engine (`AMP MIX`).
    #[inline]
    pub fn nam_b_mut(&mut self) -> &mut NamA2LiteEngine {
        &mut self.hot_lines.get_mut().nam_b
    }

    pub fn set_sample_rate(&mut self, rate: u32) {
        let normalized = if rate < 46_000 { 44_100 } else { 48_000 };
        self.sample_rate = normalized;
        self.whitebox.set_sample_rate(normalized);
        self.drum_engine.reset(normalized);
    }

    pub fn set_ir_taps(&mut self, taps: u16) {
        let norm = match taps {
            0..=768 => 512,
            769..=1536 => 1024,
            _ => 2048,
        };
        self.ir_taps = norm;
        self.ir_dyn_taps = norm;
        self.ir_dyn_hi_streak = 0;
        self.ir_dyn_lo_streak = 0;
        self.ir_dyn_prev_parts = 0;
    }

    /// Starts an 8 ms sample-accurate fade-out to silence before switching presets/NAM slots.
    pub fn start_switch_fade_out(&mut self) {
        if self.switch_fade_mode != 2 {
            self.switch_fade_mode = 1;
            self.switch_fade_pos = 0;
        }
    }

    /// Returns `true` once the preset-switch fade-out has reached silent hold (`HoldMute`).
    #[inline]
    pub fn is_switch_muted(&self) -> bool {
        self.switch_fade_mode == 2
    }

    /// Starts an 8 ms fade-in after preset/NAM state load & prewarm complete.
    pub fn start_switch_fade_in(&mut self) {
        self.switch_fade_mode = 3;
        self.switch_fade_pos = 0;
    }

    /// Eagerly pre-builds Cab 128-pt RFFT partitions outside the audio ISR during preset switches.
    pub fn ensure_ir_partitions_ready(&mut self) {
        if !self.ir_fft_ready && self.ir_taps > 0 {
            self.rebuild_ir_partitions();
        }
    }

    /// Zeroes post-NAM tone-stack & Amp-Mix EQ states cleanly before unmuting after an async NAM prewarm.
    pub fn reset_nam_post_eq(&mut self) {
        self.eq_low_l[3] = 0.0;
        self.eq_low_r[3] = 0.0;
        self.eq_hi_l[3] = 0.0;
        self.eq_hi_r[3] = 0.0;
        self.nam_ts_l = [BiquadState::zeroed(); 3];
        self.nam_ts_r = [BiquadState::zeroed(); 3];
        self.amp_mix_eq_lo = 0.0;
        self.amp_mix_eq_hi = 0.0;
        self.amp_mix_a_nam_ts = [BiquadState::zeroed(); 3];
        self.amp_mix_nam_ts = [BiquadState::zeroed(); 3];
        self.nam_ts_cache_key = [[0; 4]; 6];
    }

    #[inline]
    pub fn is_ir_fft_ready(&self) -> bool {
        self.ir_fft_ready
    }

    /// Returns `true` when any active slot in the current chain executes Neural Amp Modeler inference.
    pub fn preset_uses_nam(&self) -> bool {
        self.slots.iter().enumerate().any(|(i, s)| {
            if !s.enabled || crate::is_effect_empty(s.effect_id) {
                return false;
            }
            let cat = effect_category_from_id(s.effect_id, i);
            cat == 3 || (cat == crate::CAT_AMP_MIX && (s.params[0] >= 7.5 || s.params[6] >= 7.5))
        })
    }

    /// Dynamic IR tap governor (600 MHz legacy helper): scales active partitioned FFT taps (`256..=ir_taps`).
    pub fn update_dynamic_ir_budget(&mut self, isr_cycles: u32) {
        self.update_dynamic_ir_budget_for(isr_cycles, 800_000);
    }

    /// Clock-aware dynamic IR tap governor: scales active partitioned FFT taps (`256..=ir_taps`)
    /// under sustained Cortex-M7F overload (`> 80%`) and restores user `ir_taps` once headroom returns (`< 67.5%`).
    pub fn update_dynamic_ir_budget_for(&mut self, isr_cycles: u32, block_budget_cycles: u32) {
        if self.ir_taps <= 256 {
            self.ir_dyn_taps = self.ir_taps;
            return;
        }
        let cab_enabled = self.slots.iter().enumerate().any(|(idx, s)| {
            !crate::is_effect_empty(s.effect_id)
                && s.enabled
                && effect_category_from_id(s.effect_id, idx) == 6
        });
        if !cab_enabled {
            self.ir_dyn_hi_streak = 0;
            self.ir_dyn_lo_streak = 0;
            return;
        }
        if self.ir_dyn_taps == 0 || self.ir_dyn_taps > self.ir_taps {
            self.ir_dyn_taps = self.ir_taps;
        }
        let budget = block_budget_cycles.max(100_000) as u64;
        let hi_thresh = ((budget * 85) / 100) as u32;
        let crit_thresh = ((budget * 90) / 100) as u32;
        let lo_thresh = ((budget * 72) / 100) as u32;
        if isr_cycles > hi_thresh {
            self.ir_dyn_lo_streak = 0;
            self.ir_dyn_hi_streak = self.ir_dyn_hi_streak.saturating_add(1);
            if self.ir_dyn_hi_streak >= 4 {
                self.ir_dyn_hi_streak = 0;
                self.ir_dyn_taps = match self.ir_dyn_taps {
                    1537..=u16::MAX => 1024,
                    769..=1536 => 512,
                    385..=768 if isr_cycles > crit_thresh => 256,
                    _ => self.ir_dyn_taps,
                };
            }
        } else if isr_cycles < lo_thresh && self.ir_dyn_taps < self.ir_taps {
            self.ir_dyn_hi_streak = 0;
            self.ir_dyn_lo_streak = self.ir_dyn_lo_streak.saturating_add(1);
            if self.ir_dyn_lo_streak >= 180 {
                self.ir_dyn_lo_streak = 0;
                let stepped = match self.ir_dyn_taps {
                    0..=384 => 512,
                    385..=768 => 1024,
                    _ => 2048,
                };
                self.ir_dyn_taps = stepped.min(self.ir_taps);
            }
        } else {
            self.ir_dyn_hi_streak = 0;
            self.ir_dyn_lo_streak = 0;
        }
    }

    /// Rebuilds the 32 x 64-tap zero-padded 128-pt RFFT partitions from `fx_lines.ir_coeffs_rev`
    /// (and `ir_coeffs_rev_r` when `cab_is_stereo_ir` is true).
    #[inline(never)]
    pub fn rebuild_ir_partitions(&mut self) {
        let is_stereo = self.cab_is_stereo_ir;
        {
            let lines = self.fx_lines.get_mut();
            let hot = self.hot_lines.get_mut();
            const INV_PART: f32 = 1.0 / (IR_PART_LEN as f32);
            for p in 0..IR_MAX_PARTS {
                let mut seg = [0.0f32; IR_FFT_LEN];
                for i in 0..IR_PART_LEN {
                    let tap_idx = p * IR_PART_LEN + i;
                    seg[i] = lines.ir_coeffs_rev[MAX_IR_TAPS - 1 - tap_idx] * INV_PART;
                }
                rfft_128(&seg, &mut hot.ir_part_fft[p]);
                if is_stereo {
                    let mut seg_r = [0.0f32; IR_FFT_LEN];
                    for i in 0..IR_PART_LEN {
                        let tap_idx = p * IR_PART_LEN + i;
                        seg_r[i] = lines.ir_coeffs_rev_r[MAX_IR_TAPS - 1 - tap_idx] * INV_PART;
                    }
                    rfft_128(&seg_r, &mut lines.ir_part_fft_r[p]);
                }
            }
            hot.clear_ir_fdl();
        }
        self.ir_prev_in_l.fill(0.0);
        self.ir_prev_in_r.fill(0.0);
        self.ir_fdl_head_l = 0;
        self.ir_fdl_head_r = 0;
        self.ir_fdl_r_synced = !is_stereo;
        self.ir_mono_streak = 0;
        self.ir_fft_ready = true;
        self.ir_dyn_prev_parts = 0;
    }

    /// Synthesizes a clean-room 2048-tap minimum-phase 2x12 speaker cabinet IR at boot (sliced by active `ir_taps`).
    #[inline(never)]
    pub fn load_default_ir(&mut self) {
        {
            let lines = self.fx_lines.get_mut();
            for i in 0..MAX_IR_TAPS {
                let n = i as f32;
                // Minimum-phase damped multi-resonance cabinet envelope (peaked at n=0, fast decay)
                let env = 1.0 / (1.0 + n * 0.055 + n * n * 0.0005);
                let res = 0.65 * fast_sin((n * 0.042 + 0.25) % 1.0)
                    + 0.35 * fast_sin((n * 0.115 + 0.18) % 1.0);
                let mut v = if i == 0 { 0.55 } else { env * res * 0.35 };
                if i >= MAX_IR_TAPS - 64 {
                    let k = (i - (MAX_IR_TAPS - 64)) as f32 / 64.0;
                    v *= 1.0 - k;
                }
                lines.ir_coeffs_rev[MAX_IR_TAPS - 1 - i] = v;
            }
            let scale = ir_scale(MAX_IR_TAPS, |i| lines.ir_coeffs_rev[MAX_IR_TAPS - 1 - i]);
            for c in &mut lines.ir_coeffs_rev {
                *c *= scale;
            }
            lines.clear_cab_hist();
        }
        if self.ir_taps == 0 {
            self.ir_taps = IR_TAPS as u16;
        }
        if self.ir_dyn_taps == 0 || self.ir_dyn_taps > self.ir_taps {
            self.ir_dyn_taps = self.ir_taps;
        }
        self.cab_lo_l = 0.0;
        self.cab_lo_r = 0.0;
        self.cab_hi_l = 0.0;
        self.cab_hi_r = 0.0;
        self.cab_has_user_ir = false;
        self.cab_is_stereo_ir = false;
        self.cab_is_nam = false;
        self.cab_sim.clear_state();
        self.rebuild_ir_partitions();
    }

    /// Loads up to 2048 24-bit `[i32]` WAV IR taps (`CMD_UPLOAD_CAB`) or a `STIR` stereo IR (`1 -> 2` ch).
    #[inline(never)]
    pub fn load_cab_ir_i32(&mut self, payload: &[u8]) {
        if payload.len() >= 16 && payload[0..4] == crate::STIR_MAGIC {
            let _ = self.load_cab_ir_stereo_i32(payload);
            return;
        }
        let sample_count = (payload.len() / 4).min(MAX_IR_TAPS);
        if sample_count == 0 {
            return;
        }
        self.cab_has_user_ir = true;
        self.cab_is_stereo_ir = false;
        self.cab_is_nam = false;
        {
            let lines = self.fx_lines.get_mut();
            lines.ir_coeffs_rev.fill(0.0);
            for i in 0..sample_count {
                let off = i * 4;
                let s = i32::from_le_bytes([
                    payload[off],
                    payload[off + 1],
                    payload[off + 2],
                    payload[off + 3],
                ]);
                let mut v = (s as f32) / 8_388_608.0;
                if i >= sample_count.saturating_sub(32) && sample_count > 32 {
                    v *= (sample_count - i) as f32 / 32.0;
                }
                lines.ir_coeffs_rev[MAX_IR_TAPS - 1 - i] = v;
            }
            let scale = ir_scale(sample_count, |i| lines.ir_coeffs_rev[MAX_IR_TAPS - 1 - i]);
            for i in (MAX_IR_TAPS - sample_count)..MAX_IR_TAPS {
                lines.ir_coeffs_rev[i] *= scale;
            }
            lines.clear_cab_hist();
        }
        if self.ir_taps == 0 {
            self.ir_taps = IR_TAPS as u16;
        }
        if self.ir_dyn_taps == 0 || self.ir_dyn_taps > self.ir_taps {
            self.ir_dyn_taps = self.ir_taps;
        }
        self.cab_lo_l = 0.0;
        self.cab_lo_r = 0.0;
        self.cab_hi_l = 0.0;
        self.cab_hi_r = 0.0;
        self.rebuild_ir_partitions();
    }

    /// Rebuilds the 32 x 64-tap zero-padded 128-pt RFFT partitions for Cab B from `lines.ir_b_coeffs_rev`.
    #[inline(never)]
    pub fn rebuild_cab_b_partitions(&mut self) {
        {
            let lines = self.fx_lines.get_mut();
            let hot = self.hot_lines.get_mut();
            const INV_PART: f32 = 1.0 / (IR_PART_LEN as f32);
            for p in 0..IR_MAX_PARTS {
                let mut seg = [0.0f32; IR_FFT_LEN];
                for i in 0..IR_PART_LEN {
                    let tap_idx = p * IR_PART_LEN + i;
                    seg[i] = lines.ir_b_coeffs_rev[MAX_IR_TAPS - 1 - tap_idx] * INV_PART;
                }
                rfft_128(&seg, &mut hot.ir_b_part_fft[p]);
            }
            hot.clear_ir_b_fdl();
            lines.clear_amp_mix();
        }
        self.ir_b_prev_in.fill(0.0);
        self.ir_b_fdl_head = 0;
        self.ir_b_fft_ready = true;
        self.ir_b_lo = 0.0;
        self.ir_b_hi = 0.0;
    }

    /// Loads default synthesized 2x12 cab IR into `Amp Mix` Cab B.
    #[inline(never)]
    pub fn load_cab_b_default_ir(&mut self) {
        {
            let lines = self.fx_lines.get_mut();
            for i in 0..MAX_IR_TAPS {
                let n = i as f32;
                let env = 1.0 / (1.0 + n * 0.055 + n * n * 0.0005);
                let res = 0.65 * fast_sin((n * 0.042 + 0.25) % 1.0)
                    + 0.35 * fast_sin((n * 0.115 + 0.18) % 1.0);
                let mut v = if i == 0 { 0.55 } else { env * res * 0.35 };
                if i >= MAX_IR_TAPS - 64 {
                    let k = (i - (MAX_IR_TAPS - 64)) as f32 / 64.0;
                    v *= 1.0 - k;
                }
                lines.ir_b_coeffs_rev[MAX_IR_TAPS - 1 - i] = v;
            }
            let scale = ir_scale(MAX_IR_TAPS, |i| lines.ir_b_coeffs_rev[MAX_IR_TAPS - 1 - i]);
            for c in &mut lines.ir_b_coeffs_rev {
                *c *= scale;
            }
        }
        self.rebuild_cab_b_partitions();
    }

    /// Loads Q15 user IR taps into `Amp Mix` Cab B.
    #[inline(never)]
    pub fn load_cab_b_ir_i16(&mut self, taps: &[i16]) {
        let n = taps.len().min(MAX_IR_TAPS);
        if n == 0 {
            self.load_cab_b_default_ir();
            return;
        }
        let fade = |i: usize| -> f32 {
            if n > 32 && i >= n - 32 { (n - i) as f32 / 32.0 } else { 1.0 }
        };
        let scale = ir_scale(n, |i| taps[i] as f32 / 32768.0 * fade(i));
        {
            let lines = self.fx_lines.get_mut();
            lines.ir_b_coeffs_rev.fill(0.0);
            for (i, &t) in taps.iter().enumerate().take(n) {
                lines.ir_b_coeffs_rev[MAX_IR_TAPS - 1 - i] = t as f32 / 32768.0 * fade(i) * scale;
            }
        }
        self.rebuild_cab_b_partitions();
    }

    /// Loads a `STIR` stereo (`1 -> 2` channel) 24-bit `[i32]` user Cab/Linear `.nam` IR payload.
    #[inline(never)]
    pub fn load_cab_ir_stereo_i32(&mut self, payload: &[u8]) -> bool {
        if payload.len() < 16 || payload[0..4] != crate::STIR_MAGIC {
            return false;
        }
        let flags = u16::from_le_bytes([payload[4], payload[5]]);
        let raw_taps = u16::from_le_bytes([payload[6], payload[7]]) as usize;
        let max_fit = ((payload.len() - 16) / 8).min(crate::CAB_STEREO_IR_TAPS);
        let sample_count = raw_taps.min(max_fit);
        if sample_count == 0 {
            return false;
        }
        let raw_linear = (flags & 1) != 0;
        self.cab_has_user_ir = true;
        self.cab_is_stereo_ir = true;
        self.cab_is_nam = false;
        {
            let lines = self.fx_lines.get_mut();
            lines.ir_coeffs_rev.fill(0.0);
            lines.ir_coeffs_rev_r.fill(0.0);
            let r_base = 16 + sample_count * 4;
            for i in 0..sample_count {
                let lo = 16 + i * 4;
                let ro = r_base + i * 4;
                let sl = i32::from_le_bytes([payload[lo], payload[lo + 1], payload[lo + 2], payload[lo + 3]]);
                let sr = i32::from_le_bytes([payload[ro], payload[ro + 1], payload[ro + 2], payload[ro + 3]]);
                let mut vl = (sl as f32) / 8_388_608.0;
                let mut vr = (sr as f32) / 8_388_608.0;
                if !raw_linear && i >= sample_count.saturating_sub(32) && sample_count > 32 {
                    let w = (sample_count - i) as f32 / 32.0;
                    vl *= w;
                    vr *= w;
                }
                lines.ir_coeffs_rev[MAX_IR_TAPS - 1 - i] = vl;
                lines.ir_coeffs_rev_r[MAX_IR_TAPS - 1 - i] = vr;
            }
            if !raw_linear {
                let sl = ir_scale(sample_count, |i| lines.ir_coeffs_rev[MAX_IR_TAPS - 1 - i]);
                let sr = ir_scale(sample_count, |i| lines.ir_coeffs_rev_r[MAX_IR_TAPS - 1 - i]);
                let scale = sl.min(sr);
                for i in (MAX_IR_TAPS - sample_count)..MAX_IR_TAPS {
                    lines.ir_coeffs_rev[i] *= scale;
                    lines.ir_coeffs_rev_r[i] *= scale;
                }
            }
            lines.clear_cab_hist();
        }
        if self.ir_taps == 0 {
            self.ir_taps = IR_TAPS as u16;
        }
        if self.ir_dyn_taps == 0 || self.ir_dyn_taps > self.ir_taps {
            self.ir_dyn_taps = self.ir_taps;
        }
        self.cab_lo_l = 0.0;
        self.cab_lo_r = 0.0;
        self.cab_hi_l = 0.0;
        self.cab_hi_r = 0.0;
        self.rebuild_ir_partitions();
        true
    }

    /// Loads stored Q15 stereo (`1 -> 2` ch) user IR taps from NOR flash bank without stack copies.
    #[inline(never)]
    pub fn load_cab_ir_stereo_i16(&mut self, taps_l: &[i16], taps_r: &[i16]) {
        let n = taps_l.len().min(taps_r.len()).min(crate::CAB_STEREO_IR_TAPS);
        if n == 0 {
            self.load_default_ir();
            return;
        }
        self.cab_has_user_ir = true;
        self.cab_is_stereo_ir = true;
        self.cab_is_nam = false;
        let fade = |i: usize| -> f32 {
            if n > 512 && i >= n - 32 { (n - i) as f32 / 32.0 } else { 1.0 }
        };
        let sl = ir_scale(n, |i| taps_l[i] as f32 / 32768.0 * fade(i));
        let sr = ir_scale(n, |i| taps_r[i] as f32 / 32768.0 * fade(i));
        let scale = sl.min(sr);
        {
            let lines = self.fx_lines.get_mut();
            lines.ir_coeffs_rev.fill(0.0);
            lines.ir_coeffs_rev_r.fill(0.0);
            for i in 0..n {
                let w = fade(i) * scale / 32768.0;
                lines.ir_coeffs_rev[MAX_IR_TAPS - 1 - i] = taps_l[i] as f32 * w;
                lines.ir_coeffs_rev_r[MAX_IR_TAPS - 1 - i] = taps_r[i] as f32 * w;
            }
            lines.clear_cab_hist();
        }
        if self.ir_taps == 0 {
            self.ir_taps = IR_TAPS as u16;
        }
        if self.ir_dyn_taps == 0 || self.ir_dyn_taps > self.ir_taps {
            self.ir_dyn_taps = self.ir_taps;
        }
        self.cab_lo_l = 0.0;
        self.cab_lo_r = 0.0;
        self.cab_hi_l = 0.0;
        self.cab_hi_r = 0.0;
        self.rebuild_ir_partitions();
    }

    /// Loads a nonlinear `.nam` (`OPNM`) model directly into the `CAB` slot's isolated NAM engine.
    #[inline(never)]
    pub fn load_cab_nam_opnm(&mut self, opnm: &[u8], deferred: bool) -> Result<(), &'static str> {
        let lines = self.fx_lines.get_mut();
        if deferred {
            lines.cab_nam.decode_opnm_deferred(opnm)?;
        } else {
            lines.cab_nam.decode_opnm(opnm)?;
        }
        self.cab_has_user_ir = true;
        self.cab_is_stereo_ir = false;
        self.cab_is_nam = true;
        self.cab_lo_l = 0.0;
        self.cab_lo_r = 0.0;
        self.cab_hi_l = 0.0;
        self.cab_hi_r = 0.0;
        Ok(())
    }

    /// Prewarms the isolated nonlinear `CAB` NAM engine if deferred loading left it un-prewarmed.
    pub fn cab_nam_prewarm_if_needed(&mut self) {
        if !self.cab_is_nam {
            return;
        }
        let lines = self.fx_lines.get_mut();
        if lines.cab_nam.loaded && !lines.cab_nam.prewarmed {
            if lines.cab_nam.is_a2_lite {
                lines.cab_nam.prewarm_a2_lite_instant();
            } else {
                lines.cab_nam.begin_async_prewarm(50.0, 50.0);
                while !lines.cab_nam.step_async_prewarm(256) {}
            }
        }
    }

    /// Loads a stored Q15 user IR (bank slot) without large stack temporaries.
    #[inline(never)]
    pub fn load_cab_ir_i16(&mut self, taps: &[i16]) {
        let n = taps.len().min(MAX_IR_TAPS);
        if n == 0 {
            self.load_default_ir();
            return;
        }
        self.cab_has_user_ir = true;
        self.cab_is_stereo_ir = false;
        self.cab_is_nam = false;
        let fade = |i: usize| -> f32 {
            if n > 32 && i >= n - 32 { (n - i) as f32 / 32.0 } else { 1.0 }
        };
        let scale = ir_scale(n, |i| taps[i] as f32 / 32768.0 * fade(i));
        {
            let lines = self.fx_lines.get_mut();
            lines.ir_coeffs_rev.fill(0.0);
            for (i, &t) in taps.iter().enumerate().take(n) {
                lines.ir_coeffs_rev[MAX_IR_TAPS - 1 - i] = t as f32 / 32768.0 * fade(i) * scale;
            }
            lines.clear_cab_hist();
        }
        if self.ir_taps == 0 {
            self.ir_taps = IR_TAPS as u16;
        }
        if self.ir_dyn_taps == 0 || self.ir_dyn_taps > self.ir_taps {
            self.ir_dyn_taps = self.ir_taps;
        }
        self.cab_lo_l = 0.0;
        self.cab_lo_r = 0.0;
        self.cab_hi_l = 0.0;
        self.cab_hi_r = 0.0;
        self.rebuild_ir_partitions();
    }

    /// Clears transient filter, DC blocker, and delay/reverb tail state when switching presets.
    pub fn clear_fx_states(&mut self) {
        self.midi_smooth_active = [[false; crate::MAX_SLOT_PARAMS]; BLOCK_COUNT];
        self.midi_smooth_any = false;
        self.comp_env_l.fill(0.0);
        self.comp_env_r.fill(0.0);
        self.comp_gain_smooth.fill(1.0);
        self.comp_sc_hp_l.fill(0.0);
        self.comp_sc_hp_r.fill(0.0);
        self.gate_env.fill(0.0);
        self.gate_gain.fill(1.0);
        self.gate_hold.fill(0);
        self.gate_open.fill(false);
        self.poly_drop.d0 = 0.0;
        self.poly_drop.d1 = 0.0;
        self.poly_drop.smooth_mix = -1.0;
        self.poly_drop.smooth_level = -1.0;
        self.poly_drop.dc_x = 0.0;
        self.poly_drop.dc_y = 0.0;
        self.poly_drop.buf_mut().fill(0.0);
        self.wah_lp_l.fill(0.0);
        self.wah_lp_r.fill(0.0);
        self.wah_bp_l.fill(0.0);
        self.wah_bp_r.fill(0.0);
        self.cab_lp_l.fill(0.0);
        self.cab_lp_r.fill(0.0);
        self.eq_low_l.fill(0.0);
        self.eq_low_r.fill(0.0);
        self.eq_hi_l.fill(0.0);
        self.eq_hi_r.fill(0.0);
        for eqs in &mut self.eq_state {
            eqs.l = [BiquadState::zeroed(); 7];
            eqs.r = [BiquadState::zeroed(); 7];
        }
        self.nam_pre_smooth = 1.0;
        self.nam_post_smooth = 1.0;
        self.nam_smooth_init = false;
        self.nam_b_pre_smooth = 1.0;
        self.nam_b_post_smooth = 1.0;
        self.nam_b_smooth_init = false;
        self.nam_ood_env = [0.0; 7];
        self.nam_power_l.clear();
        self.nam_power_r.clear();
        self.nam_b_power_l.clear();
        self.nam_b_power_r.clear();
        self.nam_b_ts_l = [BiquadState::zeroed(); 3];
        self.nam_b_ts_r = [BiquadState::zeroed(); 3];
        self.nam_ts_l = [BiquadState::zeroed(); 3];
        self.nam_ts_r = [BiquadState::zeroed(); 3];
        self.amp_mix_a_nam_ts = [BiquadState::zeroed(); 3];
        self.amp_mix_nam_ts = [BiquadState::zeroed(); 3];
        self.nam_ts_cache_key = [[0; 4]; 6];
        self.prev_in_l.fill(0.0);
        self.prev_in_r.fill(0.0);
        self.dc_in_l.fill(0.0);
        self.dc_in_r.fill(0.0);
        self.dc_out_l.fill(0.0);
        self.dc_out_r.fill(0.0);
        self.cab_lo_l = 0.0;
        self.cab_lo_r = 0.0;
        self.cab_hi_l = 0.0;
        self.cab_hi_r = 0.0;
        self.cab_delay_idx = 0;
        self.cab_sim.clear_state();
        self.dst_aux_l = [DstAuxCh::zeroed(); BLOCK_COUNT];
        self.dst_aux_r = [DstAuxCh::zeroed(); BLOCK_COUNT];
        self.ir_prev_in_l.fill(0.0);
        self.ir_prev_in_r.fill(0.0);
        self.ir_fdl_head_l = 0;
        self.ir_fdl_head_r = 0;
        self.ir_fdl_r_synced = true;
        self.ir_mono_streak = 0;
        self.ir_dyn_prev_parts = 0;
        if let Some(hot) = self.hot_lines.try_get_mut() {
            hot.clear_ir_fdl();
        }
        if let Some(lines) = self.fx_lines.try_get_mut() {
            lines.clear_cab_delay();
            lines.clear_cab_room();
            lines.clear_cab_hist();
        }
        self.geq_l = [BiquadState::zeroed(); 6];
        self.geq_r = [BiquadState::zeroed(); 6];
        self.geq_cleared = true;
        self.delay_tap_smooth.fill(0.0);
        self.delay_tap_target.fill(0.0);
        self.delay_tap_alt.fill(0.0);
        self.delay_xfade.fill(1.0);
        self.delay_tap_r_smooth.fill(0.0);
        self.delay_tap_r_target.fill(0.0);
        self.delay_tap_r_alt.fill(0.0);
        self.delay_xfade_r.fill(1.0);
        self.delay_lfo_phase.fill(0.0);
        self.delay_flutter_phase.fill(0.0);
        self.delay_hpf_l.fill(0.0);
        self.delay_hpf_r.fill(0.0);
        self.delay_lpf_l.fill(0.0);
        self.delay_lpf_r.fill(0.0);
        self.delay_mix_smooth.fill(0.0);
        self.delay_fb_smooth.fill(0.0);
        self.delay_tail_energy.fill(0.0);
        self.dly_duck_env.fill(0.0);
        self.dly_ep3_hp_l.fill(0.0);
        self.dly_ep3_hp_r.fill(0.0);
        self.rvb_pd_smooth.fill(-1.0);
        self.rvb_lfo_phase.fill(0.0);
        self.rvb_shim_phase.fill(0.0);
        self.rvb_shim_phase2.fill(0.0);
        for b in &mut self.rvb_damp_lp {
            b.fill(0.0);
        }
        self.rvb_locut_l.fill(0.0);
        self.rvb_locut_r.fill(0.0);
        self.rvb_hicut_l.fill(0.0);
        self.rvb_hicut_r.fill(0.0);
        self.rvb_dc_x_l.fill(0.0);
        self.rvb_dc_y_l.fill(0.0);
        self.rvb_dc_x_r.fill(0.0);
        self.rvb_dc_y_r.fill(0.0);
        self.rvb_shim_lp_l.fill(0.0);
        self.rvb_shim_lp_r.fill(0.0);
        self.rvb_shim_dc_x_l.fill(0.0);
        self.rvb_shim_dc_y_l.fill(0.0);
        self.rvb_shim_dc_x_r.fill(0.0);
        self.rvb_shim_dc_y_r.fill(0.0);
        self.rvb_g_smooth.fill(-1.0);
        self.rvb_shim_smooth.fill(-1.0);
        self.rvb_damp_smooth.fill(-1.0);
        self.rvb_wet_smooth.fill(-1.0);
        self.rvb_dry_smooth.fill(-1.0);
        self.rvb_tail_energy.fill(0.0);
        self.rvb_rt60_key.fill(0);
        self.mod_phase.fill(0.0);
        self.mod_phase2.fill(0.0);
        self.mod_lpf_l.fill(0.0);
        self.mod_lpf_r.fill(0.0);
        self.mod_hp_l.fill(0.0);
        self.mod_hp_r.fill(0.0);
        for b in &mut self.phaser_ap_l {
            b.fill(0.0);
        }
        for b in &mut self.phaser_ap_r {
            b.fill(0.0);
        }
        self.phaser_fb_l.fill(0.0);
        self.phaser_fb_r.fill(0.0);
        self.rotary_horn_hz.fill(0.8);
        self.rotary_drum_hz.fill(0.6);
        self.rotary_drum_phase.fill(0.0);
        self.mod_mix_smooth.fill(-1.0);
        self.mod_rate_smooth.fill(-1.0);
        self.mod_depth_smooth.fill(-1.0);
        self.wham_phase.fill(0.0);
        self.wham_d0.fill(0.0);
        self.wham_d1.fill(0.0);
        self.wham_pedal_smooth.fill(-1.0);
        self.wham_mix_smooth.fill(-1.0);
        self.wham_lpf_l.fill(0.0);
        self.wham_lpf_r.fill(0.0);
        self.wham_aa_l.fill(BiquadState::zeroed());
        self.wham_aa_r.fill(BiquadState::zeroed());
        self.wah_pos_smooth.fill(-1.0);
        self.pre_amp_tap_l.fill(0.0);
        self.pre_amp_tap_r.fill(0.0);
        self.pre_amp_tap_valid = false;
        self.ir_b_prev_in.fill(0.0);
        self.ir_b_fdl_head = 0;
        self.ir_b_lo = 0.0;
        self.ir_b_hi = 0.0;
        self.amp_mix_align_a_idx = 0;
        self.amp_mix_align_idx = 0;
        self.amp_mix_blend_smooth = -1.0;
        self.usb_loop_send_peak = 0.0;
        self.usb_loop_return_peak = 0.0;
        self.usb_loop_send_clip_hold = 0;
        self.usb_loop_return_clip_hold = 0;
        self.usb_loop_send_gain_smooth = 1.0;
        self.usb_loop_return_gain_smooth = 1.0;
        self.amp_mix_eq_lo = 0.0;
        self.amp_mix_eq_hi = 0.0;
        self.amp_mix_nam_guarded = false;
        self.micro_doubler_st.reset(None);
        self.nam.clear_state();
        if let Some(hot) = self.hot_lines.try_get_mut() {
            hot.clear_all();
        }
        if let Some(lines) = self.fx_lines.try_get_mut() {
            lines.clear_all();
        }
    }

    /// Clears transient filter/delay/reverb state for a single slot when toggled off or switching models.
    pub fn clear_slot_state(&mut self, slot: usize) {
        let s = slot.min(BLOCK_COUNT - 1);
        self.comp_env_l[s] = 0.0;
        self.comp_env_r[s] = 0.0;
        self.gate_env[s] = 0.0;
        self.wah_lp_l[s] = 0.0;
        self.wah_lp_r[s] = 0.0;
        self.wah_bp_l[s] = 0.0;
        self.wah_bp_r[s] = 0.0;
        self.wah_pos_smooth[s] = -1.0;
        self.cab_lp_l[s] = 0.0;
        self.cab_lp_r[s] = 0.0;
        self.eq_low_l[s] = 0.0;
        self.eq_low_r[s] = 0.0;
        self.eq_hi_l[s] = 0.0;
        self.eq_hi_r[s] = 0.0;
        self.prev_in_l[s] = 0.0;
        self.prev_in_r[s] = 0.0;
        self.dc_in_l[s] = 0.0;
        self.dc_in_r[s] = 0.0;
        self.dc_out_l[s] = 0.0;
        self.dc_out_r[s] = 0.0;
        self.dst_aux_l[s] = DstAuxCh::zeroed();
        self.dst_aux_r[s] = DstAuxCh::zeroed();
        self.mod_phase[s] = 0.0;
        let cat = effect_category_from_id(self.slots[s].effect_id, s);
        match cat {
            0 => {
                self.comp_gain_smooth[s] = 1.0;
                self.comp_sc_hp_l[s] = 0.0;
                self.comp_sc_hp_r[s] = 0.0;
            }
            3 => {
                let nam_ord = (0..BLOCK_COUNT)
                    .filter_map(|pos| {
                        let si = (self.order[pos] as usize).min(BLOCK_COUNT - 1);
                        let eid = self.slots[si].effect_id;
                        (!crate::is_effect_empty(eid) && effect_category_from_id(eid, si) == 3).then_some(si)
                    })
                    .position(|si| si == s)
                    .unwrap_or(0);
                if nam_ord == 0 {
                    self.nam.clear_state();
                    self.nam_pre_smooth = 1.0;
                    self.nam_post_smooth = 1.0;
                    self.nam_smooth_init = false;
                    self.nam_ood_env[0] = 0.0;
                    self.nam_ood_env[1] = 0.0;
                    self.nam_power_l.clear();
                    self.nam_power_r.clear();
                    self.nam_ts_l = [BiquadState::zeroed(); 3];
                    self.nam_ts_r = [BiquadState::zeroed(); 3];
                } else {
                    if let Some(hot) = self.hot_lines.try_get_mut() {
                        hot.nam_b.clear_state();
                    }
                    self.nam_b_pre_smooth = 1.0;
                    self.nam_b_post_smooth = 1.0;
                    self.nam_b_smooth_init = false;
                    self.nam_ood_env[2] = 0.0;
                    self.nam_ood_env[3] = 0.0;
                    self.nam_b_power_l.clear();
                    self.nam_b_power_r.clear();
                    self.nam_b_ts_l = [BiquadState::zeroed(); 3];
                    self.nam_b_ts_r = [BiquadState::zeroed(); 3];
                }
                self.dc_in_l[s] = 0.0;
                self.dc_out_l[s] = 0.0;
                self.dc_in_r[s] = 0.0;
                self.dc_out_r[s] = 0.0;
            }
            4 => self.whitebox.clear_state(),
            5 => {
                self.gate_gain[s] = 1.0;
                self.gate_hold[s] = 0;
                self.gate_open[s] = false;
            }
            6 => {
                self.nam_ood_env[6] = 0.0;
                self.cab_sim.clear_state();
                if let Some(lines) = self.fx_lines.try_get_mut() {
                    lines.clear_cab_hist();
                }
                self.cab_lo_l = 0.0;
                self.cab_lo_r = 0.0;
                self.cab_hi_l = 0.0;
                self.cab_hi_r = 0.0;
                self.ir_prev_in_l.fill(0.0);
                self.ir_prev_in_r.fill(0.0);
                self.ir_fdl_head_l = 0;
                self.ir_fdl_head_r = 0;
                self.ir_fdl_r_synced = true;
                self.ir_mono_streak = 0;
                self.ir_dyn_prev_parts = 0;
                if let Some(hot) = self.hot_lines.try_get_mut() {
                    hot.clear_ir_fdl();
                }
                if let Some(lines) = self.fx_lines.try_get_mut() {
                    lines.clear_cab_room();
                }
            }
            7 => {
                self.eq_state[s].l = [BiquadState::zeroed(); 7];
                self.eq_state[s].r = [BiquadState::zeroed(); 7];
            }
            12 => {
                self.nam_ood_env[4] = 0.0;
                self.nam_ood_env[5] = 0.0;
                self.ir_b_prev_in.fill(0.0);
                self.ir_b_fdl_head = 0;
                self.ir_b_lo = 0.0;
                self.ir_b_hi = 0.0;
                self.amp_mix_align_a_idx = 0;
                self.amp_mix_align_idx = 0;
                self.amp_mix_blend_smooth = -1.0;
        self.usb_loop_send_peak = 0.0;
        self.usb_loop_return_peak = 0.0;
        self.usb_loop_send_clip_hold = 0;
        self.usb_loop_return_clip_hold = 0;
        self.usb_loop_send_gain_smooth = 1.0;
        self.usb_loop_return_gain_smooth = 1.0;
                self.amp_mix_eq_lo = 0.0;
                self.amp_mix_eq_hi = 0.0;
                self.amp_mix_a_nam_ts = [BiquadState::zeroed(); 3];
                self.amp_mix_nam_ts = [BiquadState::zeroed(); 3];
                self.amp_mix_nam_guarded = false;
                self.whitebox.banks[0].clear_state();
                self.whitebox.banks[2].clear_state();
                if let Some(hot) = self.hot_lines.try_get_mut() {
                    hot.clear_ir_b_fdl();
                    hot.nam_b.clear_state();
                }
                if let Some(lines) = self.fx_lines.try_get_mut() {
                    lines.clear_amp_mix();
                }
            }
            8 => {
                self.mod_phase2.fill(0.0);
                self.mod_lpf_l.fill(0.0);
                self.mod_lpf_r.fill(0.0);
                self.mod_hp_l.fill(0.0);
                self.mod_hp_r.fill(0.0);
                for b in &mut self.phaser_ap_l {
                    b.fill(0.0);
                }
                for b in &mut self.phaser_ap_r {
                    b.fill(0.0);
                }
                self.phaser_fb_l.fill(0.0);
                self.phaser_fb_r.fill(0.0);
                self.rotary_horn_hz.fill(0.8);
                self.rotary_drum_hz.fill(0.6);
                self.rotary_drum_phase.fill(0.0);
                self.mod_mix_smooth.fill(-1.0);
                self.mod_rate_smooth.fill(-1.0);
                self.mod_depth_smooth.fill(-1.0);
                self.wham_phase.fill(0.0);
                self.wham_d0.fill(0.0);
                self.wham_d1.fill(0.0);
                self.wham_pedal_smooth.fill(-1.0);
                self.wham_mix_smooth.fill(-1.0);
                self.wham_lpf_l.fill(0.0);
                self.wham_lpf_r.fill(0.0);
                self.wham_aa_l.fill(BiquadState::zeroed());
                self.wham_aa_r.fill(BiquadState::zeroed());
                if let Some(hot) = self.hot_lines.try_get_mut() {
                    hot.clear_mod();
                }
            }
            9 => {
                self.delay_tap_smooth.fill(0.0);
                self.delay_tap_target.fill(0.0);
                self.delay_tap_alt.fill(0.0);
                self.delay_xfade.fill(1.0);
                self.delay_tap_r_smooth.fill(0.0);
                self.delay_tap_r_target.fill(0.0);
                self.delay_tap_r_alt.fill(0.0);
                self.delay_xfade_r.fill(1.0);
                self.delay_lfo_phase.fill(0.0);
                self.delay_flutter_phase.fill(0.0);
                self.delay_hpf_l.fill(0.0);
                self.delay_hpf_r.fill(0.0);
                self.delay_lpf_l.fill(0.0);
                self.delay_lpf_r.fill(0.0);
                self.delay_mix_smooth.fill(0.0);
                self.delay_fb_smooth.fill(0.0);
                self.delay_tail_energy.fill(0.0);
                self.dly_duck_env.fill(0.0);
                self.dly_ep3_hp_l.fill(0.0);
                self.dly_ep3_hp_r.fill(0.0);
                if let Some(lines) = self.fx_lines.try_get_mut() {
                    lines.clear_delay();
                }
            }
            10 => {
                self.rvb_pd_smooth.fill(-1.0);
                self.rvb_lfo_phase.fill(0.0);
                self.rvb_shim_phase.fill(0.0);
                self.rvb_shim_phase2.fill(0.0);
                for b in &mut self.rvb_damp_lp {
                    b.fill(0.0);
                }
                self.rvb_locut_l.fill(0.0);
                self.rvb_locut_r.fill(0.0);
                self.rvb_hicut_l.fill(0.0);
                self.rvb_hicut_r.fill(0.0);
                self.rvb_dc_x_l.fill(0.0);
                self.rvb_dc_y_l.fill(0.0);
                self.rvb_dc_x_r.fill(0.0);
                self.rvb_dc_y_r.fill(0.0);
                self.rvb_shim_lp_l.fill(0.0);
                self.rvb_shim_lp_r.fill(0.0);
                self.rvb_shim_dc_x_l.fill(0.0);
                self.rvb_shim_dc_y_l.fill(0.0);
                self.rvb_shim_dc_x_r.fill(0.0);
                self.rvb_shim_dc_y_r.fill(0.0);
                self.rvb_g_smooth.fill(-1.0);
                self.rvb_shim_smooth.fill(-1.0);
                self.rvb_damp_smooth.fill(-1.0);
                self.rvb_wet_smooth.fill(-1.0);
                self.rvb_dry_smooth.fill(-1.0);
                self.rvb_tail_energy.fill(0.0);
                self.rvb_rt60_key.fill(0);
                if let Some(hot) = self.hot_lines.try_get_mut() {
                    hot.clear_diff();
                }
                if let Some(lines) = self.fx_lines.try_get_mut() {
                    lines.clear_reverb();
                }
            }
            _ => {}
        }
    }

    /// Estimates real Cortex-M7F @ 600 MHz CPU load (%) for telemetry & UI headroom display.
    pub fn estimated_cpu_pct(&self) -> f32 {
        let mut pct = 1.5f32;
        let sr_scale = if self.sample_rate == 44_100 {
            44_100.0 / 48_000.0
        } else {
            1.0
        };
        for (idx, slot) in self.slots.iter().enumerate() {
            if !slot.enabled || crate::is_effect_empty(slot.effect_id) {
                continue;
            }
            let cat = effect_category_from_id(slot.effect_id, idx);
            let model = effect_model_from_id(slot.effect_id, idx);
            pct += match cat {
                3 => self.nam.estimated_cpu_pct(),
                4 if self.whitebox.spec.enabled => 1.8, // Custom physical analog whitebox model
                4 => crate::whitebox::builtin_amp_meta(model).est_cpu_pct,
                6 if self.ir_taps > 0 => {
                    let eff_scale = (self.ir_dyn_taps.max(256).min(self.ir_taps) as f32) / 512.0;
                    1.2 + 0.65 * eff_scale // UPOLS 128-pt RFFT overlap-save in ITCM
                }
                7 => 1.6, // Parametric / 7-band Graphic / 3-band EQ
                12 => {
                    let src_a = (slot.params[0].clamp(0.0, 17.0) + 0.5) as usize;
                    let src_b = (slot.params[6].clamp(0.0, 17.0) + 0.5) as usize;
                    let cost_a = if src_a < 8 {
                        crate::whitebox::builtin_amp_meta(src_a).est_cpu_pct
                    } else {
                        self.nam.estimated_cpu_pct()
                    };
                    let cost_b = if src_b < 8 {
                        crate::whitebox::builtin_amp_meta(src_b).est_cpu_pct
                    } else {
                        self.nam.estimated_cpu_pct()
                    };
                    0.5 + cost_a + cost_b
                }
                8 => 1.5,                              // Pro stereo modulation (Tri-Chorus / Rotary / Phaser / TZF)
                9 => 1.6,                              // Stereo cubic-Hermite delay + feedback EQ/sat
                10 if model == 4 => 3.0,               // 8-ch FDN Reverb + Shimmer pitch
                10 => 2.1,                             // 8-ch modulated Hadamard FDN Reverb
                _ => 1.2,
            };
        }
        (pct * sr_scale).min(99.5)
    }

    pub fn active_mask(&self) -> u16 {
        let mut mask = 0u16;
        for (i, s) in self.slots.iter().enumerate() {
            if s.enabled && !crate::is_effect_empty(s.effect_id) {
                mask |= 1 << i;
            }
        }
        mask
    }

    pub fn empty_mask(&self) -> u16 {
        let mut mask = 0u16;
        for (i, s) in self.slots.iter().enumerate() {
            if crate::is_effect_empty(s.effect_id) {
                mask |= 1 << i;
            }
        }
        mask
    }

    /// Processes a mono audio block in-place through all active effects in `self.order`.
    pub fn process_block(&mut self, samples: &mut [f32]) {
        let mut scratch_r = [0.0f32; 64];
        let n = samples.len().min(64);
        scratch_r[..n].copy_from_slice(&samples[..n]);
        self.process_stereo_block(&mut samples[..n], &mut scratch_r[..n]);
    }

    /// Arms Preset-to-Preset Spillover trails (safe zero-cost no-op when disabled).
    #[inline]
    pub fn trigger_spillover(&mut self, decay_fb: f32) {
        if self.spillover_enabled {
            self.spillover_st.trigger(decay_fb);
        }
    }

    /// Arms a transparent `1.0 ms` (`48`-sample) additive delta de-click fade for gapless scene switches.
    #[inline]
    pub fn trigger_scene_ramp(&mut self) {
        self.scene_ramp_armed = true;
        self.scene_ramp_pos = 48;
    }

    /// Points active NAM inference at a pre-staged SDRAM scene NAM slot (`None` uses `self.nam`).
    #[inline]
    pub fn set_active_scene_nam_ptr(&mut self, ptr: Option<*mut NamA2LiteEngine>) {
        self.active_scene_nam_ptr = ptr;
    }

    #[inline(always)]
    fn active_nam_ref(&self) -> &NamA2LiteEngine {
        match self.active_scene_nam_ptr {
            Some(ptr) => unsafe { &*ptr },
            None => &self.nam,
        }
    }

    #[inline(always)]
    fn active_nam_mut(&mut self) -> &mut NamA2LiteEngine {
        match self.active_scene_nam_ptr {
            Some(ptr) => unsafe { &mut *ptr },
            None => &mut self.nam,
        }
    }

    /// Queues a zip-free parameter target update (continuous params glide via one-pole smoother;
    /// discrete switches snap immediately).
    #[inline]
    pub fn queue_midi_smooth_param(&mut self, slot: usize, param: usize, target: f32, is_discrete: bool) {
        let s = slot.min(BLOCK_COUNT - 1);
        let p = param.min(crate::MAX_SLOT_PARAMS - 1);
        let safe = if target.is_finite() { target } else { 0.0 };
        if is_discrete || !self.slots[s].enabled || !self.slots[s].params[p].is_finite() {
            self.slots[s].params[p] = safe;
            self.midi_smooth_active[s][p] = false;
        } else {
            self.midi_smooth_target[s][p] = safe;
            self.midi_smooth_active[s][p] = true;
            self.midi_smooth_any = true;
        }
    }

    #[cfg_attr(target_os = "none", unsafe(link_section = ".text.itcm_dsp"))]
    #[inline(always)]
    fn step_midi_param_smoothers(&mut self) {
        if !self.midi_smooth_any {
            return;
        }
        let mut any_left = false;
        for s in 0..BLOCK_COUNT {
            for p in 0..crate::MAX_SLOT_PARAMS {
                if self.midi_smooth_active[s][p] {
                    let tgt = self.midi_smooth_target[s][p];
                    let cur = self.slots[s].params[p];
                    let diff = tgt - cur;
                    let eps = (tgt.abs() + 1.0) * 1.5e-4;
                    if diff.abs() <= eps {
                        self.slots[s].params[p] = tgt;
                        self.midi_smooth_active[s][p] = false;
                    } else {
                        self.slots[s].params[p] = cur + diff * 0.20;
                        any_left = true;
                    }
                }
            }
        }
        self.midi_smooth_any = any_left;
    }

    /// Processes stereo `(left, right)` blocks (`<= 64` samples) through the 12-slot signal chain.
    pub fn process_stereo_block(&mut self, left: &mut [f32], right: &mut [f32]) {
        self.process_stereo_block_with_usb_loop(left, right, None);
    }

    #[cfg_attr(target_os = "none", unsafe(link_section = ".text.itcm_dsp"))]
    pub fn process_stereo_block_with_usb_loop(
        &mut self,
        left: &mut [f32],
        right: &mut [f32],
        mut usb_loop: Option<&mut UsbFxLoopBlock<'_>>,
    ) {
        self.step_midi_param_smoothers();
        let n = left.len().min(right.len()).min(64);
        let left = &mut left[..n];
        let right = &mut right[..n];

        let mut in_pk = 0.0f32;
        let mut in_sq = 0.0f32;
        let mut in_clip = false;
        for (l, r) in left.iter_mut().zip(right.iter_mut()) {
            if !l.is_finite() {
                *l = 0.0;
                in_clip = true;
            }
            if !r.is_finite() {
                *r = 0.0;
                in_clip = true;
            }
            let s = *l;
            if !self.tuner_ext_input {
                let ti = self.tuner_idx & TUNER_RING_MASK;
                self.tuner_buf_mut()[ti] = s;
                self.tuner_idx = (ti + 1) & TUNER_RING_MASK;
            }
            let a = s.abs().max(r.abs());
            if a > in_pk {
                in_pk = a;
            }
            if a >= 1.0 {
                in_clip = true;
            }
            in_sq += s * s;
        }
        self.input_block_peak = sanitize_meter_peak(in_pk);
        let prev_in_pk = sanitize_meter_peak(self.input_peak);
        self.input_peak = sanitize_meter_peak(in_pk).max(prev_in_pk * 0.995);
        let blk_rms = if n > 0 && in_sq.is_finite() && in_sq > 1.0e-12 {
            let mean = in_sq / (n as f32);
            let mut y = f32::from_bits(0x1FBD_1DF5 + (mean.to_bits() >> 1));
            y = 0.5 * (y + mean / y.max(1e-12));
            y = 0.5 * (y + mean / y.max(1e-12));
            if y.is_finite() { y.clamp(0.0, 4.0) } else { 0.0 }
        } else {
            0.0
        };
        let prev_in_rms = sanitize_meter_peak(self.input_rms);
        self.input_rms = blk_rms.max(prev_in_rms * 0.97);
        if GR_METER_ACTIVE.load(Ordering::Relaxed) {
            self.dynamics_gr_db = [0.0; BLOCK_COUNT];
        }

        let mut blk_nam = 0u32;
        let mut blk_wb = 0u32;
        let mut blk_cab = 0u32;
        let mut blk_irb = 0u32;
        let mut blk_rvb = 0u32;
        let mut blk_dly = 0u32;
        let mut blk_mod = 0u32;
        let mut blk_eq = 0u32;
        let mut blk_other = 0u32;
        let mut usb_loop_visited = false;

        if !self.global_bypass {
            let mut is_stereo = left[..n] != right[..n];
            let mut nam_bank = 0usize;
            let mut mod_bank = 0usize;
            let mut amp_bank = 0usize;
            let mut delay_bank = 0usize;
            let mut rvb_bank = 0usize;
            let capture_spill = self.spillover_enabled && !self.spillover_st.is_draining() && n <= 64;
            let mut spill_wet_l = [0.0f32; 64];
            let mut spill_wet_r = [0.0f32; 64];
            let mut had_spill_wet = false;
            for idx_pos in 0..BLOCK_COUNT {
                let slot_idx = (self.order[idx_pos] as usize).min(BLOCK_COUNT - 1);
                if crate::is_effect_empty(self.slots[slot_idx].effect_id) {
                    continue;
                }
                let route = self.routes[slot_idx].min(2);
                let cat = effect_category_from_id(self.slots[slot_idx].effect_id, slot_idx);
                let model = effect_model_from_id(self.slots[slot_idx].effect_id, slot_idx);
                if !self.slots[slot_idx].enabled {
                    if cat == 9 {
                        let b = delay_bank.min(FX_BANKS - 1);
                        delay_bank += 1;
                        if self.delay_tail_energy[b] > 0.0 {
                            let params = self.slots[slot_idx].params;
                            if params[10] >= 0.5 && self.delay_tail_energy[b] > 3.16e-5 {
                                if !is_stereo {
                                    right[..n].copy_from_slice(&left[..n]);
                                    is_stereo = true;
                                }
                                let t0 = dwt_cyccnt_inline();
                                self.run_stereo_delay(slot_idx, model, b, left, right, &params, route, true);
                                blk_dly = blk_dly.saturating_add(dwt_cyccnt_inline().wrapping_sub(t0));
                            } else {
                                self.delay_tail_energy[b] = 0.0;
                            }
                        }
                    } else if cat == 10 {
                        let b = rvb_bank.min(FX_BANKS - 1);
                        rvb_bank += 1;
                        if self.rvb_tail_energy[b] > 0.0 {
                            let params = self.slots[slot_idx].params;
                            if params[9] >= 0.5 && self.rvb_tail_energy[b] > 3.16e-5 {
                                if !is_stereo {
                                    right[..n].copy_from_slice(&left[..n]);
                                    is_stereo = true;
                                }
                                let t0 = dwt_cyccnt_inline();
                                self.run_stereo_reverb(model, b, left, right, &params, route, true);
                                blk_rvb = blk_rvb.saturating_add(dwt_cyccnt_inline().wrapping_sub(t0));
                            } else {
                                self.rvb_tail_energy[b] = 0.0;
                            }
                        }
                    } else if cat == 3 {
                        nam_bank += 1;
                    } else if cat == 4 {
                        amp_bank += 1;
                    } else if cat == 8 {
                        mod_bank += 1;
                    }
                    continue;
                }
                if cat == crate::CAT_USB_FX_LOOP {
                    if let Some(loop_block) = usb_loop.as_deref_mut() {
                        const USB_LOOP_CLIP_THRESH: f32 = 0.944; // -0.5 dBFS
                        const USB_LOOP_CLIP_HOLD_BLOCKS: u16 = 1125; // ~1.5 s @ 750 blocks/s
                        const USB_LOOP_GAIN_ALPHA: f32 = 0.015;
                        if !is_stereo {
                            right.copy_from_slice(left);
                        }
                        let raw_send_db = self.slots[slot_idx].params[crate::USB_FX_SEND_PARAM_IDX];
                        let raw_ret_db = self.slots[slot_idx].params[crate::USB_FX_RETURN_PARAM_IDX];
                        // Sanitize non-finite or legacy uninitialized values (e.g. `50.0` default) to `0.0 dB`
                        // so upgrading presets never triggers an unexpected +12 dB boost.
                        let send_db = if raw_send_db.is_finite()
                            && (crate::USB_FX_LEVEL_MIN_DB..=crate::USB_FX_LEVEL_MAX_DB).contains(&raw_send_db)
                        {
                            raw_send_db
                        } else {
                            0.0
                        };
                        let ret_db = if raw_ret_db.is_finite()
                            && (crate::USB_FX_LEVEL_MIN_DB..=crate::USB_FX_LEVEL_MAX_DB).contains(&raw_ret_db)
                        {
                            raw_ret_db
                        } else {
                            0.0
                        };
                        let send_tgt = if send_db == 0.0 { 1.0 } else { exp10_db(send_db).clamp(0.0, 4.0) };
                        let ret_tgt = if ret_db == 0.0 { 1.0 } else { exp10_db(ret_db).clamp(0.0, 4.0) };
                        let mut sg = if self.usb_loop_send_gain_smooth.is_finite() {
                            self.usb_loop_send_gain_smooth
                        } else {
                            send_tgt
                        };
                        let mut send_pk = 0.0f32;
                        for i in 0..n {
                            sg += USB_LOOP_GAIN_ALPHA * (send_tgt - sg);
                            let sl = left[i] * sg;
                            let sr = right[i] * sg;
                            left[i] = sl;
                            right[i] = sr;
                            let a = sl.abs().max(sr.abs());
                            if a > send_pk {
                                send_pk = a;
                            }
                        }
                        self.usb_loop_send_gain_smooth = sg;
                        loop_block.exchange(left, right);
                        let mut rg = if self.usb_loop_return_gain_smooth.is_finite() {
                            self.usb_loop_return_gain_smooth
                        } else {
                            ret_tgt
                        };
                        let mut ret_pk = 0.0f32;
                        for i in 0..n {
                            rg += USB_LOOP_GAIN_ALPHA * (ret_tgt - rg);
                            let rl = left[i] * rg;
                            let rr = right[i] * rg;
                            left[i] = rl;
                            right[i] = rr;
                            let a = rl.abs().max(rr.abs());
                            if a > ret_pk {
                                ret_pk = a;
                            }
                        }
                        self.usb_loop_return_gain_smooth = rg;
                        let sp = sanitize_meter_peak(send_pk);
                        let rp = sanitize_meter_peak(ret_pk);
                        self.usb_loop_send_peak = sp.max(self.usb_loop_send_peak * 0.90);
                        self.usb_loop_return_peak = rp.max(self.usb_loop_return_peak * 0.90);
                        if sp >= USB_LOOP_CLIP_THRESH {
                            self.usb_loop_send_clip_hold = USB_LOOP_CLIP_HOLD_BLOCKS;
                        } else {
                            self.usb_loop_send_clip_hold = self.usb_loop_send_clip_hold.saturating_sub(1);
                        }
                        if rp >= USB_LOOP_CLIP_THRESH {
                            self.usb_loop_return_clip_hold = USB_LOOP_CLIP_HOLD_BLOCKS;
                        } else {
                            self.usb_loop_return_clip_hold = self.usb_loop_return_clip_hold.saturating_sub(1);
                        }
                        usb_loop_visited = true;
                        is_stereo = true;
                    }
                    continue;
                }
                if (route != 0 || matches!(cat, 6 | 8 | 9 | 10 | 12)) && !is_stereo {
                    right[..n].copy_from_slice(&left[..n]);
                    is_stereo = true;
                }
                let eff_route = if !is_stereo && route == 0 { 1 } else { route };
                let slot = self.slots[slot_idx];
                if let Some(ufx_slot) = crate::user_fx_slot_from_id(slot.effect_id) {
                    let t0 = dwt_cyccnt_inline();
                    let sr = self.sample_rate.max(44_100) as f32;
                    let bpm = self.tempo_bpm.clamp(40, 300) as f32;
                    if let Some(bank) = self.user_fx_bank_mut() {
                        bank.process_slot(
                            ufx_slot,
                            &mut left[..n],
                            &mut right[..n],
                            &slot.params,
                            eff_route,
                            sr,
                            bpm,
                            dwt_cyccnt_inline,
                        );
                    }
                    blk_other = blk_other.saturating_add(dwt_cyccnt_inline().wrapping_sub(t0));
                    continue;
                }
                match cat {
                    0 if model == 0 => {
                        let t0 = dwt_cyccnt_inline();
                        self.run_comp_stereo(slot_idx, left, right, &slot.params, eff_route);
                        blk_other = blk_other.saturating_add(dwt_cyccnt_inline().wrapping_sub(t0));
                    }
                    0 if model == 4 => {
                        let t0 = dwt_cyccnt_inline();
                        self.run_poly_drop_stereo(left, right, &slot.params, eff_route);
                        blk_other = blk_other.saturating_add(dwt_cyccnt_inline().wrapping_sub(t0));
                    }
                    0 if model == 5 => {
                        let t0 = dwt_cyccnt_inline();
                        let sr = self.sample_rate.max(44_100) as f32;
                        if let Some(lines) = self.fx_lines.try_get_mut() {
                            lines.acoustic_sim.process_block(left, right, &slot.params, eff_route, sr);
                        }
                        blk_other = blk_other.saturating_add(dwt_cyccnt_inline().wrapping_sub(t0));
                    }
                    0 if (6..=8).contains(&model) => {
                        let t0 = dwt_cyccnt_inline();
                        self.run_pitch_fx_stereo(model, left, right, &slot.params, eff_route);
                        blk_other = blk_other.saturating_add(dwt_cyccnt_inline().wrapping_sub(t0));
                    }
                    0 | 1 | 2 => {
                        let t0 = dwt_cyccnt_inline();
                        self.run_voiced_stereo(slot_idx, cat, model, left, right, &slot.params, eff_route);
                        blk_other = blk_other.saturating_add(dwt_cyccnt_inline().wrapping_sub(t0));
                    }
                    3 => {
                        let t0 = dwt_cyccnt_inline();
                        let inst = nam_bank.min(1);
                        nam_bank += 1;
                        self.run_nam_block(slot_idx, inst, left, right, &slot.params, eff_route);
                        blk_nam = blk_nam.saturating_add(dwt_cyccnt_inline().wrapping_sub(t0));
                    }
                    4 => {
                        let t0 = dwt_cyccnt_inline();
                        let b = amp_bank.min(FX_BANKS - 1);
                        amp_bank += 1;
                        if self.whitebox.spec.enabled {
                            self.whitebox.process_stereo_routed(left, right, &slot.params, eff_route);
                        } else {
                            self.whitebox.process_builtin_stereo_bank(b, model, left, right, &slot.params, eff_route);
                        }
                        self.amp_in_peak = self.whitebox.last_in_peak;
                        self.amp_stage_peaks = self.whitebox.last_stage_peaks;
                        self.amp_out_peak = self.whitebox.last_out_peak;
                        blk_wb = blk_wb.saturating_add(dwt_cyccnt_inline().wrapping_sub(t0));
                    }
                    5 => {
                        let t0 = dwt_cyccnt_inline();
                        self.run_gate_stereo(slot_idx, model, left, right, &slot.params, eff_route);
                        blk_other = blk_other.saturating_add(dwt_cyccnt_inline().wrapping_sub(t0));
                    }
                    6 => {
                        let t0 = dwt_cyccnt_inline();
                        self.run_cab_fir(left, right, &slot.params, route);
                        blk_cab = blk_cab.saturating_add(dwt_cyccnt_inline().wrapping_sub(t0));
                        if self.cab_last_deduped {
                            is_stereo = false;
                        }
                    }
                    crate::CAT_EQ => {
                        let t0 = dwt_cyccnt_inline();
                        match crate::EqModel::from_usize(model) {
                            crate::EqModel::Para5Band => {
                                self.run_peq5_stereo(slot_idx, left, right, &slot.params, eff_route);
                            }
                            crate::EqModel::Gtr7Band => {
                                self.run_geq7_stereo(slot_idx, false, left, right, &slot.params, eff_route);
                            }
                            crate::EqModel::Bass7Band => {
                                self.run_geq7_stereo(slot_idx, true, left, right, &slot.params, eff_route);
                            }
                            crate::EqModel::Tilt | crate::EqModel::MidBoost => {
                                self.run_voiced_stereo(slot_idx, cat, model, left, right, &slot.params, eff_route);
                            }
                        }
                        blk_eq = blk_eq.saturating_add(dwt_cyccnt_inline().wrapping_sub(t0));
                    }
                    12 => {
                        let t0 = dwt_cyccnt_inline();
                        let (wb_c, irb_c) = self.run_amp_mix_stereo(left, right, &slot.params, route);
                        let tot = dwt_cyccnt_inline().wrapping_sub(t0);
                        blk_wb = blk_wb.saturating_add(wb_c);
                        blk_irb = blk_irb.saturating_add(irb_c);
                        blk_other = blk_other.saturating_add(tot.saturating_sub(wb_c.saturating_add(irb_c)));
                    }
                    8 if model == 8 => {
                        let t0 = dwt_cyccnt_inline();
                        let sr = self.sample_rate.max(44_100) as f32;
                        if let Some(lines) = self.fx_lines.try_get_mut() {
                            self.micro_doubler_st.process_block(
                                &mut lines.micro_doubler,
                                left,
                                right,
                                &slot.params,
                                route,
                                sr,
                            );
                        }
                        blk_mod = blk_mod.saturating_add(dwt_cyccnt_inline().wrapping_sub(t0));
                    }
                    8 => {
                        let t0 = dwt_cyccnt_inline();
                        let b = mod_bank.min(FX_BANKS - 1);
                        mod_bank += 1;
                        self.run_stereo_mod(slot_idx, model, b, left, right, &slot.params, route);
                        blk_mod = blk_mod.saturating_add(dwt_cyccnt_inline().wrapping_sub(t0));
                    }
                    9 => {
                        let t0 = dwt_cyccnt_inline();
                        let b = delay_bank.min(FX_BANKS - 1);
                        delay_bank += 1;
                        let mut pre_l = [0.0f32; 64];
                        let mut pre_r = [0.0f32; 64];
                        if capture_spill {
                            pre_l[..n].copy_from_slice(&left[..n]);
                            pre_r[..n].copy_from_slice(&right[..n]);
                        }
                        self.run_stereo_delay(slot_idx, model, b, left, right, &slot.params, route, false);
                        if capture_spill {
                            for i in 0..n {
                                spill_wet_l[i] += left[i] - pre_l[i];
                                spill_wet_r[i] += right[i] - pre_r[i];
                            }
                            had_spill_wet = true;
                        }
                        blk_dly = blk_dly.saturating_add(dwt_cyccnt_inline().wrapping_sub(t0));
                    }
                    10 => {
                        let t0 = dwt_cyccnt_inline();
                        let b = rvb_bank.min(FX_BANKS - 1);
                        rvb_bank += 1;
                        let mut pre_l = [0.0f32; 64];
                        let mut pre_r = [0.0f32; 64];
                        if capture_spill {
                            pre_l[..n].copy_from_slice(&left[..n]);
                            pre_r[..n].copy_from_slice(&right[..n]);
                        }
                        self.run_stereo_reverb(model, b, left, right, &slot.params, route, false);
                        if capture_spill {
                            for i in 0..n {
                                spill_wet_l[i] += left[i] - pre_l[i];
                                spill_wet_r[i] += right[i] - pre_r[i];
                            }
                            had_spill_wet = true;
                        }
                        blk_rvb = blk_rvb.saturating_add(dwt_cyccnt_inline().wrapping_sub(t0));
                    }
                    11 => {
                        let t0 = dwt_cyccnt_inline();
                        run_volume_stereo(left, right, &slot.params, eff_route, &mut self.vol_smooth[slot_idx]);
                        blk_other = blk_other.saturating_add(dwt_cyccnt_inline().wrapping_sub(t0));
                    }
                    _ => {}
                }
            }
            if !is_stereo {
                right[..n].copy_from_slice(&left[..n]);
            }
            if self.spillover_enabled || self.spillover_st.is_draining() {
                if let Some(lines) = self.fx_lines.try_get_mut() {
                    if self.spillover_st.is_draining() {
                        self.spillover_st.process_add(&mut lines.spillover, left, right);
                    } else if self.spillover_enabled {
                        if had_spill_wet {
                            self.spillover_st.capture_wet(&mut lines.spillover, &spill_wet_l[..n], &spill_wet_r[..n]);
                        } else if n <= 64 {
                            let z = [0.0f32; 64];
                            self.spillover_st.capture_wet(&mut lines.spillover, &z[..n], &z[..n]);
                        }
                    }
                }
            }
        }

        let ema = |prev: u32, cur: u32| -> u32 {
            if prev == 0 {
                cur
            } else if cur == 0 && prev < 8 {
                0
            } else {
                (prev * 7 + cur) >> 3
            }
        };
        self.nam_cycles = ema(self.nam_cycles, blk_nam);
        self.wb_cycles = ema(self.wb_cycles, blk_wb);
        self.cab_cycles = ema(self.cab_cycles, blk_cab);
        self.ir_b_cycles = ema(self.ir_b_cycles, blk_irb);
        self.reverb_cycles = ema(self.reverb_cycles, blk_rvb);
        self.delay_cycles = ema(self.delay_cycles, blk_dly);
        self.mod_cycles = ema(self.mod_cycles, blk_mod);
        self.eq_cycles = ema(self.eq_cycles, blk_eq);
        self.other_fx_cycles = ema(self.other_fx_cycles, blk_other);
        if !usb_loop_visited {
            self.usb_loop_send_peak = sanitize_meter_peak(self.usb_loop_send_peak * 0.85);
            self.usb_loop_return_peak = sanitize_meter_peak(self.usb_loop_return_peak * 0.85);
            self.usb_loop_send_clip_hold = self.usb_loop_send_clip_hold.saturating_sub(1);
            self.usb_loop_return_clip_hold = self.usb_loop_return_clip_hold.saturating_sub(1);
        }

        if self.scene_ramp_pos > 0 {
            const SCENE_RAMP_INV: f32 = 1.0 / 48.0;
            let n_sr = left.len().min(right.len());
            if self.scene_ramp_armed && n_sr > 0 {
                self.scene_ramp_armed = false;
                self.scene_ramp_delta_l = (self.scene_ramp_hold_l - left[0]).clamp(-1.0, 1.0);
                self.scene_ramp_delta_r = (self.scene_ramp_hold_r - right[0]).clamp(-1.0, 1.0);
            }
            for i in 0..n_sr {
                if self.scene_ramp_pos == 0 {
                    break;
                }
                let w = (self.scene_ramp_pos as f32) * SCENE_RAMP_INV;
                left[i] += self.scene_ramp_delta_l * w;
                right[i] += self.scene_ramp_delta_r * w;
                self.scene_ramp_pos -= 1;
            }
        }
        let n_end = left.len().min(right.len());
        if n_end > 0 {
            self.scene_ramp_hold_l = left[n_end - 1];
            self.scene_ramp_hold_r = right[n_end - 1];
        }

        if self.switch_fade_mode != 0 {
            const INV_FADE: f32 = 1.0 / (SWITCH_FADE_SAMPLES as f32);
            let n = left.len().min(right.len());
            for i in 0..n {
                match self.switch_fade_mode {
                    1 => {
                        let g = (1.0 - (self.switch_fade_pos as f32) * INV_FADE).clamp(0.0, 1.0);
                        left[i] *= g;
                        right[i] *= g;
                        self.switch_fade_pos = self.switch_fade_pos.saturating_add(1);
                        if self.switch_fade_pos >= SWITCH_FADE_SAMPLES {
                            self.switch_fade_mode = 2;
                            self.switch_fade_pos = 0;
                        }
                    }
                    2 => {
                        left[i] = 0.0;
                        right[i] = 0.0;
                    }
                    3 => {
                        self.switch_fade_pos = self.switch_fade_pos.saturating_add(1);
                        let g = ((self.switch_fade_pos as f32) * INV_FADE).clamp(0.0, 1.0);
                        left[i] *= g;
                        right[i] *= g;
                        if self.switch_fade_pos >= SWITCH_FADE_SAMPLES {
                            self.switch_fade_mode = 0;
                            self.switch_fade_pos = 0;
                        }
                    }
                    _ => {
                        self.switch_fade_mode = 0;
                        self.switch_fade_pos = 0;
                    }
                }
            }
        }

        let mut out_pk = 0.0f32;
        let mut clip = in_clip;
        for s in left.iter_mut().chain(right.iter_mut()) {
            if !s.is_finite() {
                *s = 0.0;
                clip = true;
            }
            // Keep intermediate headroom (+18 dBFS): the global Output stage owns the final
            // level + soft limiter, so lowering master volume actually removes clipping.
            *s = s.clamp(-8.0, 8.0);
            let a = s.abs();
            if a > out_pk {
                out_pk = a;
            }
        }
        let prev_out_pk = sanitize_meter_peak(self.output_peak);
        self.output_peak = sanitize_meter_peak(out_pk).max(prev_out_pk * 0.97);
        self.output_clip = clip;
        self.blocks_processed = self.blocks_processed.wrapping_add(1);
    }

    /// Runs a deterministic stereo guitar test signal across `blocks` x 64 samples.
    pub fn run_self_test(&mut self, blocks: u16) -> CustomDspTestReport {
        let blocks = blocks.max(1);
        let mut in_sq = 0.0f64;
        let mut out_sq_l = 0.0f64;
        let mut out_sq_r = 0.0f64;
        let mut in_pk = 0.0f32;
        let mut out_pk = 0.0f32;
        let mut count = 0usize;
        let mut buf_l = [0.0f32; 64];
        let mut buf_r = [0.0f32; 64];

        let sr = self.sample_rate.max(44_100) as f32;
        for b in 0..blocks {
            for i in 0..64 {
                let n = (b as usize * 64 + i) as f32;
                let phase = (n * 196.0 / sr) % 1.0;
                let x = 0.45 * fast_sin(phase) + 0.15 * fast_sin((phase * 2.0) % 1.0);
                buf_l[i] = x;
                buf_r[i] = x;
                in_sq += (x * x) as f64;
                if x.abs() > in_pk {
                    in_pk = x.abs();
                }
                count += 1;
            }
            self.process_stereo_block(&mut buf_l, &mut buf_r);
            for i in 0..64 {
                // Report what the Output stage would deliver (post soft-limiter), not the raw headroom bus.
                let yl = soft_limit(buf_l[i]);
                let yr = soft_limit(buf_r[i]);
                out_sq_l += (yl * yl) as f64;
                out_sq_r += (yr * yr) as f64;
                let pk = yl.abs().max(yr.abs());
                if pk > out_pk {
                    out_pk = pk;
                }
            }
        }

        let inv_n = 1.0 / (count.max(1) as f64);
        CustomDspTestReport {
            blocks_processed: blocks,
            active_blocks: self.active_mask().count_ones() as u16,
            input_rms: sqrt_f32((in_sq * inv_n) as f32),
            output_rms: sqrt_f32((out_sq_l * inv_n) as f32),
            output_rms_r: sqrt_f32((out_sq_r * inv_n) as f32),
            input_peak: in_pk,
            output_peak: out_pk,
        }
    }

    /// Official Desktop NAM BasicNamToneStack (Bass LowShelf 150Hz Q=0.707 +/-20dB, Mid Peaking 425Hz Q=0.7/1.5 +/-15dB, Treble HighShelf 1800Hz Q=0.707 +/-10dB).
    #[cfg_attr(target_os = "none", unsafe(link_section = ".text.itcm_dsp"))]
    pub fn apply_nam_tonestack_ch(&mut self, buf: &mut [f32], ch: usize, bmt: [f32; 3]) {
        let sr = self.sample_rate.max(44_100) as f32;
        let ch_idx = ch.min(5);
        let b_val = if bmt[0].is_finite() { bmt[0].clamp(0.0, 10.0) } else { 5.0 };
        let m_val = if bmt[1].is_finite() { bmt[1].clamp(0.0, 10.0) } else { 5.0 };
        let t_val = if bmt[2].is_finite() { bmt[2].clamp(0.0, 10.0) } else { 5.0 };
        let bass_db = 4.0 * (b_val - 5.0);
        let mid_db = 3.0 * (m_val - 5.0);
        let treb_db = 2.0 * (t_val - 5.0);

        let use_b = bass_db.abs() > 0.01;
        let use_m = mid_db.abs() > 0.01;
        let use_t = treb_db.abs() > 0.01;
        let key = [b_val.to_bits(), m_val.to_bits(), t_val.to_bits(), sr.to_bits()];
        let (cb, cm, ct) = if self.nam_ts_cache_key[ch_idx] == key {
            let c = self.nam_ts_cache_coeffs[ch_idx];
            (c[0], c[1], c[2])
        } else {
            let cb = if use_b {
                biquad_low_shelf_q(150.0, bass_db, 0.707, sr)
            } else {
                [1.0, 0.0, 0.0, 0.0, 0.0]
            };
            let cm = if use_m {
                let q = if mid_db < 0.0 { 1.5 } else { 0.7 };
                biquad_peaking(425.0, mid_db, q, sr)
            } else {
                [1.0, 0.0, 0.0, 0.0, 0.0]
            };
            let ct = if use_t {
                biquad_high_shelf_q(1800.0, treb_db, 0.707, sr)
            } else {
                [1.0, 0.0, 0.0, 0.0, 0.0]
            };
            self.nam_ts_cache_key[ch_idx] = key;
            self.nam_ts_cache_coeffs[ch_idx] = [cb, cm, ct];
            (cb, cm, ct)
        };
        let st = match ch_idx {
            0 => &mut self.nam_ts_l,
            1 => &mut self.nam_ts_r,
            2 => &mut self.amp_mix_a_nam_ts,
            3 => &mut self.amp_mix_nam_ts,
            4 => &mut self.nam_b_ts_l,
            _ => &mut self.nam_b_ts_r,
        };
        if !use_b {
            st[0] = BiquadState::zeroed();
        }
        if !use_m {
            st[1] = BiquadState::zeroed();
        }
        if !use_t {
            st[2] = BiquadState::zeroed();
        }
        if !use_b && !use_m && !use_t {
            return;
        }
        let (s0, rest) = st.split_at_mut(1);
        let (s1, s2) = rest.split_at_mut(1);
        BiquadState::process_block_3(buf, &mut s0[0], cb, &mut s1[0], cm, &mut s2[0], ct, 1.0);
    }

    #[cfg_attr(target_os = "none", unsafe(link_section = ".text.itcm_dsp"))]
    fn run_nam_block(
        &mut self,
        _slot: usize,
        inst: usize,
        left: &mut [f32],
        right: &mut [f32],
        p: &[f32],
        route: u8,
    ) {
        let use_b = inst != 0;
        let is_loaded = if use_b {
            self.hot_lines.get_mut().nam_b.loaded
        } else {
            self.active_nam_ref().loaded
        };
        if !is_loaded {
            return;
        }
        let n = left.len().min(right.len()).min(64);
        let output_db = if p[1].is_finite() { p[1].clamp(-24.0, 12.0) } else { 0.0 };
        let eq_on = !p[5].is_finite() || p[5] >= 0.5;
        let norm_on = !p[7].is_finite() || p[7] >= 0.5;
        let gain_knob = if p[NAM_GAIN_PARAM_IDX].is_finite() {
            p[NAM_GAIN_PARAM_IDX].clamp(0.0, 10.0)
        } else {
            5.0
        };
        let hw_in_dbu = if p[NAM_IN_CAL_PARAM_IDX].is_finite() {
            p[NAM_IN_CAL_PARAM_IDX].clamp(-20.0, 24.0)
        } else {
            12.0
        };
        let pwr_voice = PowerTubeVoice::from_u8(if p[NAM_PWR_AMP_PARAM_IDX].is_finite() {
            (p[NAM_PWR_AMP_PARAM_IDX].clamp(0.0, 4.0) + 0.5) as u8
        } else {
            0
        });
        let pres = if p[NAM_PRES_PARAM_IDX].is_finite() {
            p[NAM_PRES_PARAM_IDX].clamp(0.0, 10.0)
        } else {
            5.0
        };
        let res = if p[NAM_RES_PARAM_IDX].is_finite() {
            p[NAM_RES_PARAM_IDX].clamp(0.0, 10.0)
        } else {
            5.0
        };
        let sr = self.sample_rate.max(44_100) as f32;
        let (in_cal, out_cal) = if use_b {
            self.hot_lines.get_mut().nam_b.calibration_scales(hw_in_dbu, 0.0, norm_on)
        } else {
            self.active_nam_ref().calibration_scales(hw_in_dbu, 0.0, norm_on)
        };
        let unity_gain = (gain_knob - 5.0).abs() < 1e-4;
        let target_pre = nam_gain_knob_to_linear(gain_knob);
        let target_post = 1.0f32;
        let out_base = nam_volume_to_linear(output_db) * out_cal;
        let (pre_s, post_s, s_init) = if use_b {
            (&mut self.nam_b_pre_smooth, &mut self.nam_b_post_smooth, &mut self.nam_b_smooth_init)
        } else {
            (&mut self.nam_pre_smooth, &mut self.nam_post_smooth, &mut self.nam_smooth_init)
        };
        if !*s_init || !pre_s.is_finite() || !post_s.is_finite() {
            *pre_s = target_pre;
            *post_s = target_post;
            *s_init = true;
        }
        let bit_exact_unity = unity_gain
            && (*pre_s - 1.0).abs() < 1e-6
            && (*post_s - 1.0).abs() < 1e-6;

        if route == 2 {
            let mut save_l = [0.0f32; 64];
            save_l[..n].copy_from_slice(&left[..n]);
            left[..n].copy_from_slice(&right[..n]);
            self.run_nam_mono_ch(use_b, &mut left[..n], 1, p, in_cal, target_pre, out_base, bit_exact_unity, eq_on, pwr_voice, pres, res, sr);
            right[..n].copy_from_slice(&left[..n]);
            left[..n].copy_from_slice(&save_l[..n]);
        } else {
            self.run_nam_mono_ch(use_b, &mut left[..n], 0, p, in_cal, target_pre, out_base, bit_exact_unity, eq_on, pwr_voice, pres, res, sr);
            if route == 0 {
                right[..n].copy_from_slice(&left[..n]);
            }
        }
        let slot_route = self.routes[_slot.min(BLOCK_COUNT - 1)].min(2);
        let copy_pk_r = slot_route == 0 && route == 1;
        let mut pk_l = 0.0f32;
        let mut pk_r = 0.0f32;
        for &v in &left[..n] {
            let al = v.abs();
            if al > pk_l {
                pk_l = al;
            }
        }
        if copy_pk_r {
            pk_r = pk_l;
        } else if route != 1 {
            for &v in &right[..n] {
                let ar = v.abs();
                if ar > pk_r {
                    pk_r = ar;
                }
            }
        }
        self.nam_peak_l = pk_l.max(self.nam_peak_l * 0.96);
        self.nam_peak_r = pk_r.max(self.nam_peak_r * 0.96);
        self.amp_in_peak = self.input_peak;
        self.amp_out_peak = self.nam_peak_l.max(self.nam_peak_r);
        self.nam_frames = self.nam_frames.wrapping_add(1);
    }

    /// Transparent peak-envelope OOD guard for NAM captures.
    /// Bit-exact (`x * in_scale`) when `env <= thr` (`0.95` for A2-Lite `LeakyReLU`, `1.0` for legacy);
    /// proportionally limits excessive loud-pluck / boosted bass spikes to prevent piecewise-linear extrapolation collapse.
    #[cfg_attr(target_os = "none", unsafe(link_section = ".text.itcm_dsp"))]
    #[inline]
    fn apply_nam_ood_guard(env: &mut f32, buf: &mut [f32], in_scale: f32, is_a2_lite: bool) {
        const REL: f32 = 0.999_537; // ~45 ms @ 48 kHz
        const REL_64: f32 = 0.970_801_2; // REL^64
        let thr = if is_a2_lite { 0.38f32 } else { 1.0f32 };
        let mut e = if (*env).is_finite() { *env } else { 0.0 };
        if e <= thr && buf.len() == 64 && in_scale.is_finite() {
            let mut blk_pk = 0.0f32;
            let mut all_fin = true;
            for &s in buf.iter() {
                if !s.is_finite() {
                    all_fin = false;
                    break;
                }
                let a = s.abs();
                if a > blk_pk {
                    blk_pk = a;
                }
            }
            if all_fin && blk_pk * in_scale.abs() <= thr {
                for s in buf.iter_mut() {
                    *s *= in_scale;
                }
                *env = flush_denorm(e * REL_64);
                return;
            }
        }
        for s in buf.iter_mut() {
            let x_raw = *s * in_scale;
            let x = if x_raw.is_finite() { x_raw } else { 0.0 };
            let a = x.abs();
            e = flush_denorm(if a > e { a } else { e * REL });
            *s = if e > thr { x * (thr / e) } else { x };
        }
        *env = e;
    }

    #[allow(clippy::too_many_arguments)]
    #[cfg_attr(target_os = "none", unsafe(link_section = ".text.itcm_dsp"))]
    #[inline(never)]
    fn run_nam_mono_ch(
        &mut self,
        use_b: bool,
        buf: &mut [f32],
        ch: usize,
        p: &[f32],
        in_cal: f32,
        target_pre: f32,
        out_base: f32,
        bit_exact_unity: bool,
        eq_on: bool,
        pwr_voice: PowerTubeVoice,
        pres: f32,
        res: f32,
        sr: f32,
    ) {
        let env_idx = if use_b { 2 + ch.min(1) } else { ch.min(1) };
        let ts_ch = if use_b { 4 + ch.min(1) } else { ch.min(1) };
        let is_a2 = if use_b {
            self.hot_lines.get_mut().nam_b.is_a2_lite
        } else {
            self.active_nam_ref().is_a2_lite
        };
        let pre_settled_zero = if bit_exact_unity {
            if use_b {
                self.nam_b_pre_smooth = 1.0;
                self.nam_b_post_smooth = 1.0;
            } else {
                self.nam_pre_smooth = 1.0;
                self.nam_post_smooth = 1.0;
            }
            Self::apply_nam_ood_guard(&mut self.nam_ood_env[env_idx], buf, in_cal, is_a2);
            if use_b {
                self.hot_lines.get_mut().nam_b.process_block_with_scale(buf, 1.0);
            } else {
                self.active_nam_mut().process_block_with_scale(buf, 1.0);
            }
            false
        } else {
            const SMOOTH: f32 = 0.02;
            const REL: f32 = 0.999_537;
            let thr = if is_a2 { 0.38f32 } else { 1.0f32 };
            let mut cur_pre = if use_b {
                if self.nam_b_pre_smooth.is_finite() { self.nam_b_pre_smooth } else { target_pre }
            } else if self.nam_pre_smooth.is_finite() {
                self.nam_pre_smooth
            } else {
                target_pre
            };
            if (target_pre - cur_pre).abs() < 1e-6 {
                cur_pre = target_pre;
                if use_b {
                    self.nam_b_pre_smooth = cur_pre;
                    self.nam_b_post_smooth = 1.0;
                } else {
                    self.nam_pre_smooth = cur_pre;
                    self.nam_post_smooth = 1.0;
                }
                if target_pre == 0.0 {
                    buf.fill(0.0);
                    if use_b {
                        self.hot_lines.get_mut().nam_b.process_block_with_scale(buf, 1.0);
                    } else {
                        self.active_nam_mut().process_block_with_scale(buf, 1.0);
                    }
                    buf.fill(0.0);
                    true
                } else {
                    Self::apply_nam_ood_guard(&mut self.nam_ood_env[env_idx], buf, in_cal * cur_pre, is_a2);
                    if use_b {
                        self.hot_lines.get_mut().nam_b.process_block_with_scale(buf, 1.0);
                    } else {
                        self.active_nam_mut().process_block_with_scale(buf, 1.0);
                    }
                    false
                }
            } else {
                let mut e = if self.nam_ood_env[env_idx].is_finite() { self.nam_ood_env[env_idx] } else { 0.0 };
                let mut pre_sum = 0.0f32;
                for s in buf.iter_mut() {
                    cur_pre += (target_pre - cur_pre) * SMOOTH;
                    let g = if target_pre == 0.0 && cur_pre < 1e-5 { 0.0 } else { cur_pre };
                    pre_sum += g;
                    let x_raw = *s * in_cal * g;
                    let x = if x_raw.is_finite() { x_raw } else { 0.0 };
                    let a = x.abs();
                    e = flush_denorm(if a > e { a } else { e * REL });
                    *s = if e > thr { x * (thr / e) } else { x };
                }
                if target_pre == 0.0 && cur_pre < 1e-5 {
                    cur_pre = 0.0;
                }
                self.nam_ood_env[env_idx] = e;
                if use_b {
                    self.nam_b_pre_smooth = flush_denorm(cur_pre);
                    self.nam_b_post_smooth = 1.0;
                    self.hot_lines.get_mut().nam_b.process_block_with_scale(buf, 1.0);
                } else {
                    self.nam_pre_smooth = flush_denorm(cur_pre);
                    self.nam_post_smooth = 1.0;
                    self.active_nam_mut().process_block_with_scale(buf, 1.0);
                }
                if target_pre == 0.0 && pre_sum == 0.0 {
                    buf.fill(0.0);
                }
                target_pre == 0.0 && cur_pre == 0.0
            }
        };
        if eq_on {
            self.apply_nam_tonestack_ch(buf, ts_ch, [p[2], p[3], p[4]]);
        } else {
            match ts_ch {
                0 => self.nam_ts_l = [BiquadState::zeroed(); 3],
                1 => self.nam_ts_r = [BiquadState::zeroed(); 3],
                4 => self.nam_b_ts_l = [BiquadState::zeroed(); 3],
                _ => self.nam_b_ts_r = [BiquadState::zeroed(); 3],
            }
        }
        let pwr_stage = match (use_b, ch == 0) {
            (false, true) => &mut self.nam_power_l,
            (false, false) => &mut self.nam_power_r,
            (true, true) => &mut self.nam_b_power_l,
            (true, false) => &mut self.nam_b_power_r,
        };
        if pwr_voice != PowerTubeVoice::Off && !pre_settled_zero {
            for s in buf.iter_mut() {
                let y = pwr_stage.process_sample(*s, pwr_voice, pres, res, 1.0, sr);
                *s = if y.is_finite() { y } else { 0.0 };
            }
        } else if pwr_voice == PowerTubeVoice::Off {
            pwr_stage.clear();
        }
        for s in buf.iter_mut() {
            let y = *s * out_base;
            *s = if y.is_finite() { y } else { 0.0 };
        }
    }

    /// Model-voiced PRE / WAH / DST / AMP / EQ processing (distinct circuits per model).
    #[allow(clippy::too_many_arguments)]
    #[cfg_attr(target_os = "none", unsafe(link_section = ".text.itcm_dsp"))]
    fn run_voiced_stereo(
        &mut self,
        slot: usize,
        cat: usize,
        model: usize,
        left: &mut [f32],
        right: &mut [f32],
        p: &[f32],
        route: u8,
    ) {
        let sr = self.sample_rate.max(44_100) as f32;
        if route == 0
            && left.len() == right.len()
            && left == right
            && (self.comp_env_l[slot] - self.comp_env_r[slot]).abs() < 1e-6
            && (self.cab_lp_l[slot] - self.cab_lp_r[slot]).abs() < 1e-6
            && (self.eq_low_l[slot] - self.eq_low_r[slot]).abs() < 1e-6
            && (self.wah_lp_l[slot] - self.wah_lp_r[slot]).abs() < 1e-6
            && (self.wah_bp_l[slot] - self.wah_bp_r[slot]).abs() < 1e-6
            && (self.prev_in_l[slot] - self.prev_in_r[slot]).abs() < 1e-6
            && (self.dc_in_l[slot] - self.dc_in_r[slot]).abs() < 1e-6
            && (self.dc_out_l[slot] - self.dc_out_r[slot]).abs() < 1e-6
            && (self.dst_aux_l[slot].adaa_u - self.dst_aux_r[slot].adaa_u).abs() < 1e-6
            && (self.dst_aux_l[slot].adaa2_u - self.dst_aux_r[slot].adaa2_u).abs() < 1e-6
            && (self.dst_aux_l[slot].slew - self.dst_aux_r[slot].slew).abs() < 1e-6
            && (self.dst_aux_l[slot].f1 - self.dst_aux_r[slot].f1).abs() < 1e-6
            && (self.dst_aux_l[slot].bq0.z1 - self.dst_aux_r[slot].bq0.z1).abs() < 1e-6
            && (self.dst_aux_l[slot].bq1.z1 - self.dst_aux_r[slot].bq1.z1).abs() < 1e-6
        {
            let mut st = [
                self.comp_env_l[slot],
                self.cab_lp_l[slot],
                self.eq_low_l[slot],
                self.wah_lp_l[slot],
                self.wah_bp_l[slot],
                self.prev_in_l[slot],
                self.dc_in_l[slot],
                self.dc_out_l[slot],
            ];
            let mut aux = self.dst_aux_l[slot];
            let mut wah_s = self.wah_pos_smooth[slot];
            voice_ch(cat, model, sr, p, &mut st, &mut aux, &mut wah_s, left);
            self.wah_pos_smooth[slot] = wah_s;
            self.comp_env_l[slot] = st[0];
            self.comp_env_r[slot] = st[0];
            self.cab_lp_l[slot] = st[1];
            self.cab_lp_r[slot] = st[1];
            self.eq_low_l[slot] = st[2];
            self.eq_low_r[slot] = st[2];
            self.wah_lp_l[slot] = st[3];
            self.wah_lp_r[slot] = st[3];
            self.wah_bp_l[slot] = st[4];
            self.wah_bp_r[slot] = st[4];
            self.prev_in_l[slot] = st[5];
            self.prev_in_r[slot] = st[5];
            self.dc_in_l[slot] = st[6];
            self.dc_in_r[slot] = st[6];
            self.dc_out_l[slot] = st[7];
            self.dc_out_r[slot] = st[7];
            self.dst_aux_l[slot] = aux;
            self.dst_aux_r[slot] = aux;
            right.copy_from_slice(left);
            return;
        }
        let wah_start = self.wah_pos_smooth[slot];
        let mut wah_s_l = wah_start;
        let mut wah_s_r = wah_start;
        if route != 2 {
            let mut st = [
                self.comp_env_l[slot],
                self.cab_lp_l[slot],
                self.eq_low_l[slot],
                self.wah_lp_l[slot],
                self.wah_bp_l[slot],
                self.prev_in_l[slot],
                self.dc_in_l[slot],
                self.dc_out_l[slot],
            ];
            let mut aux = self.dst_aux_l[slot];
            voice_ch(cat, model, sr, p, &mut st, &mut aux, &mut wah_s_l, left);
            self.comp_env_l[slot] = st[0];
            self.cab_lp_l[slot] = st[1];
            self.eq_low_l[slot] = st[2];
            self.wah_lp_l[slot] = st[3];
            self.wah_bp_l[slot] = st[4];
            self.prev_in_l[slot] = st[5];
            self.dc_in_l[slot] = st[6];
            self.dc_out_l[slot] = st[7];
            self.dst_aux_l[slot] = aux;
        }
        if route != 1 {
            let mut st = [
                self.comp_env_r[slot],
                self.cab_lp_r[slot],
                self.eq_low_r[slot],
                self.wah_lp_r[slot],
                self.wah_bp_r[slot],
                self.prev_in_r[slot],
                self.dc_in_r[slot],
                self.dc_out_r[slot],
            ];
            let mut aux = self.dst_aux_r[slot];
            voice_ch(cat, model, sr, p, &mut st, &mut aux, &mut wah_s_r, right);
            self.comp_env_r[slot] = st[0];
            self.cab_lp_r[slot] = st[1];
            self.eq_low_r[slot] = st[2];
            self.wah_lp_r[slot] = st[3];
            self.wah_bp_r[slot] = st[4];
            self.prev_in_r[slot] = st[5];
            self.dc_in_r[slot] = st[6];
            self.dc_out_r[slot] = st[7];
            self.dst_aux_r[slot] = aux;
        }
        self.wah_pos_smooth[slot] = if route != 2 { wah_s_l } else { wah_s_r };
    }

    /// Studio Compressor (`0=VCA`, `1=OPTO`, `2=FET`) with sidechain HPF, real dB Threshold, Ratio,
    /// Attack/Release (ms), Makeup (dB), Parallel Mix (%), and All-Buttons / Limit (`p[8]`).
    fn run_comp_stereo(
        &mut self,
        slot: usize,
        left: &mut [f32],
        right: &mut [f32],
        p: &[f32],
        route: u8,
    ) {
        let thresh_db = if p[0].is_finite() { p[0].clamp(-48.0, 0.0) } else { -18.0 };
        let ratio_raw = if p[1].is_finite() { p[1].clamp(1.5, 20.0) } else { 4.0 };
        let att_ms = if p[2].is_finite() { p[2].clamp(0.5, 100.0) } else { 10.0 };
        let rel_ms = if p[3].is_finite() { p[3].clamp(10.0, 1000.0) } else { 120.0 };
        let makeup_db = if p[4].is_finite() { p[4].clamp(0.0, 24.0) } else { 4.0 };
        let sc_hz = if p[5].is_finite() { p[5].clamp(20.0, 250.0) } else { 60.0 };
        let mix = norm_0_100(p[6]);
        let mode = if p[7].is_finite() { (p[7].clamp(0.0, 2.0) + 0.5) as usize } else { 0 };
        let all_btn = p[8].is_finite() && p[8] >= 0.5;

        let sr = self.sample_rate.max(44_100) as f32;
        let sc_a = one_pole_hz_coeff(sc_hz, sr);
        let ratio = match (mode, all_btn) {
            (2, true) => 20.0,                // 1176 All-Buttons-In ("British Mode")
            (1, true) => 12.0,                // LA-2A Limit switch
            (0, true) => (ratio_raw * 1.8).min(20.0), // Dyna snappy punch
            _ => ratio_raw,
        };
        let eff_att = match (mode, all_btn) {
            (2, true) => 0.12,
            (2, false) => (att_ms * 0.35).max(0.25),
            (1, _) => (att_ms * 1.4).max(2.0),
            (0, true) => (att_ms * 0.45).max(0.5),
            _ => att_ms,
        };
        let eff_rel = match (mode, all_btn) {
            (2, true) => (rel_ms * 0.45).max(25.0),
            (1, true) => rel_ms.max(65.0),
            (1, false) => rel_ms.max(60.0),
            (0, true) => (rel_ms * 0.65).max(20.0),
            _ => rel_ms,
        };
        let att_c = one_pole_ms_coeff(eff_att, sr);
        let rel_c = one_pole_ms_coeff(eff_rel, sr);
        let opto_slow_c = one_pole_ms_coeff(650.0, sr);
        let makeup_g = exp10_db(makeup_db + if all_btn && mode == 2 { 3.5 } else { 0.0 });
        let knee = match (mode, all_btn) {
            (2, true) => 0.6,
            (2, false) => 1.5,
            (1, true) => 2.5,
            (1, false) => 6.0,
            (0, true) => 1.2,
            _ => 3.5,
        };
        let eff_thresh = if all_btn { (thresh_db - 4.5).max(-48.0) } else { thresh_db };
        let slope = 1.0 - 1.0 / ratio;
        let mut env = if self.comp_env_l[slot].is_finite() { self.comp_env_l[slot] } else { 0.0 };
        let mut env_slow = if self.comp_env_r[slot].is_finite() { self.comp_env_r[slot] } else { 0.0 };
        let mut gain = if self.comp_gain_smooth[slot].is_finite() { self.comp_gain_smooth[slot] } else { 1.0 };
        let mut sc_l = if self.comp_sc_hp_l[slot].is_finite() { self.comp_sc_hp_l[slot] } else { 0.0 };
        let mut sc_r = if self.comp_sc_hp_r[slot].is_finite() { self.comp_sc_hp_r[slot] } else { 0.0 };

        for (l, r) in left.iter_mut().zip(right.iter_mut()) {
            if !(*l).is_finite() {
                *l = 0.0;
            }
            if !(*r).is_finite() {
                *r = 0.0;
            }
            let det = match route {
                1 => {
                    sc_l = flush_denorm(sc_l + sc_a * (*l - sc_l));
                    (*l - sc_l).abs()
                }
                2 => {
                    sc_r = flush_denorm(sc_r + sc_a * (*r - sc_r));
                    (*r - sc_r).abs()
                }
                _ => {
                    sc_l = flush_denorm(sc_l + sc_a * (*l - sc_l));
                    sc_r = flush_denorm(sc_r + sc_a * (*r - sc_r));
                    (*l - sc_l).abs().max((*r - sc_r).abs())
                }
            };
            let env_c = if det > env { att_c } else { rel_c };
            env = flush_denorm(env + env_c * (det - env));
            let det_eff = if mode == 1 {
                // Optical 2-stage cell release: fast initial drop + 650 ms secondary tail
                let slow_c = if det > env_slow { att_c } else { opto_slow_c };
                env_slow = flush_denorm(env_slow + slow_c * (det - env_slow));
                env.max(env_slow * 0.72)
            } else {
                env
            };
            let level_db = fast_log2(det_eff.max(1e-6)) * 6.0206;
            let diff_db = level_db - eff_thresh;
            let over_db = if diff_db <= -knee * 0.5 {
                0.0
            } else if diff_db >= knee * 0.5 {
                diff_db
            } else {
                let x = diff_db + knee * 0.5;
                (x * x) / (2.0 * knee)
            };
            let target_g = exp10_db(-over_db * slope) * makeup_g;
            let g_c = if target_g < gain { att_c } else { rel_c };
            gain = flush_denorm(gain + g_c * (target_g - gain));

            if route != 2 {
                let dry = *l;
                let mut wet = dry * gain;
                if mode == 2 {
                    let drv = if all_btn { 1.35 } else { 0.95 };
                    wet = fast_tanh(wet * drv + 0.045 * wet * wet) * (1.02 / drv.max(0.95));
                } else if mode == 1 {
                    wet = fast_tanh(wet * 0.92 + 0.025 * wet * wet) * 1.08;
                }
                *l = dry * (1.0 - mix) + wet * mix;
            }
            if route != 1 {
                let dry = *r;
                let mut wet = dry * gain;
                if mode == 2 {
                    let drv = if all_btn { 1.35 } else { 0.95 };
                    wet = fast_tanh(wet * drv + 0.045 * wet * wet) * (1.02 / drv.max(0.95));
                } else if mode == 1 {
                    wet = fast_tanh(wet * 0.92 + 0.025 * wet * wet) * 1.08;
                }
                *r = dry * (1.0 - mix) + wet * mix;
            }
        }
        self.comp_env_l[slot] = if env.is_finite() { env } else { 0.0 };
        self.comp_env_r[slot] = if env_slow.is_finite() { env_slow } else { 0.0 };
        self.comp_gain_smooth[slot] = if gain.is_finite() { gain } else { 1.0 };
        self.comp_sc_hp_l[slot] = if sc_l.is_finite() { sc_l } else { 0.0 };
        self.comp_sc_hp_r[slot] = if sc_r.is_finite() { sc_r } else { 0.0 };
        if GR_METER_ACTIVE.load(Ordering::Relaxed) {
            let gr_lin = (gain / makeup_g.max(1e-6)).clamp(0.031622776, 1.0);
            let gr_db = (fast_log2(gr_lin) * 6.0206).clamp(-30.0, 0.0);
            self.dynamics_gr_db[slot] = if gr_db.is_finite() { gr_db } else { 0.0 };
        }
    }

    fn run_gate_stereo(&mut self, slot: usize, model: usize, left: &mut [f32], right: &mut [f32], p: &[f32], route: u8) {
        let thresh_db = if p[0].is_finite() { p[0].clamp(-80.0, -20.0) } else { -52.0 };
        if thresh_db <= -79.5 {
            self.gate_gain[slot] = 1.0;
            self.gate_open[slot] = true;
            self.gate_hold[slot] = 0;
            return;
        }
        let decay_ms = if p[1].is_finite() { p[1].clamp(50.0, 500.0) } else { 120.0 };
        let hyst_db = if p[2].is_finite() { p[2].clamp(0.0, 18.0) } else { 3.5 };
        let smooth_att = p[3].is_finite() && p[3] >= 0.5;
        let range_db = if !p[4].is_finite() || p[4] >= -0.5 {
            -60.0
        } else {
            p[4].clamp(-80.0, -6.0)
        };
        let floor_gain = exp10_db(range_db).clamp(0.0001, 0.5);
        let thresh_open = exp10_db(thresh_db);
        // True dB-domain hysteresis (e.g., 3.5 dB -> 0.66834x of open threshold).
        let thresh_close = thresh_open * exp10_db(-hyst_db);
        let expander = model == 1;
        let sr = self.sample_rate.max(44_100) as f32;
        let hold_max = (sr * 0.025) as u32; // 25 ms hold prevents choppy sustain tails
        let att_env = one_pole_ms_coeff(0.25, sr);
        let rel_env = one_pole_ms_coeff(12.0, sr);
        let coef_open = one_pole_ms_coeff(if smooth_att { 12.0 } else { 0.5 }, sr);
        let coef_close = one_pole_ms_coeff(decay_ms, sr);
        let env = &mut self.gate_env[slot];
        let g = &mut self.gate_gain[slot];
        let open_flag = &mut self.gate_open[slot];
        let mut hold = self.gate_hold[slot];
        if !(*env).is_finite() {
            *env = 0.0;
        }
        if !(*g).is_finite() {
            *g = 1.0;
        }

        let inv_thresh_open = 1.0 / (thresh_open + 1.0e-7);
        for (l, r) in left.iter_mut().zip(right.iter_mut()) {
            let sl = if route != 2 { if (*l).is_finite() { *l } else { 0.0 } } else { 0.0 };
            let sr_s = if route != 1 { if (*r).is_finite() { *r } else { 0.0 } } else { 0.0 };
            if route != 2 { *l = sl; }
            if route != 1 { *r = sr_s; }
            let a = match route {
                1 => sl.abs(),
                2 => sr_s.abs(),
                _ => sl.abs().max(sr_s.abs()),
            };
            let c_env = if a > *env { att_env } else { rel_env };
            let next_env = *env + c_env * (a - *env);
            *env = flush_denorm(next_env);
            let trig = if *open_flag { thresh_close } else { thresh_open };
            let target = if *env >= trig {
                *open_flag = true;
                hold = hold_max;
                1.0
            } else if hold > 0 {
                hold -= 1;
                1.0
            } else {
                *open_flag = false;
                let ratio = (*env * inv_thresh_open).clamp(0.0, 1.0);
                if expander {
                    floor_gain + (1.0 - floor_gain) * ratio * ratio * 0.35
                } else {
                    floor_gain + (1.0 - floor_gain) * ratio * ratio * 0.02
                }
            };
            let coef = if target > *g { coef_open } else { coef_close };
            let next_g = *g + coef * (target - *g);
            *g = flush_denorm(next_g).clamp(floor_gain, 1.0);
            if route != 2 {
                *l *= *g;
            }
            if route != 1 {
                *r *= *g;
            }
        }
        self.gate_hold[slot] = hold;
        if GR_METER_ACTIVE.load(Ordering::Relaxed) {
            let gr_lin = self.gate_gain[slot].clamp(0.031622776, 1.0);
            let gr_db = (fast_log2(gr_lin) * 6.0206).clamp(-30.0, 0.0);
            self.dynamics_gr_db[slot] = if gr_db.is_finite() { gr_db } else { 0.0 };
        }
    }

    /// 5-Band RBJ Parametric EQ + 12 dB/oct Butterworth Low Cut / High Cut + Output Level.
    /// Parameters (`p[0..18]`): `0=LoCut(20..500)`, `1..3=B1(30..400)`, `4..6=B2(100..1200)`,
    /// `7..9=B3(250..4000)`, `10..12=B4(800..8000)`, `13..15=B5(2000..16000)`,
    /// `16=HiCut(2000..20000)`, `17=Level(-15..+15 dB)`.
    #[cfg_attr(target_os = "none", unsafe(link_section = ".text.itcm_dsp"))]
    #[inline(never)]
    fn run_peq5_stereo(&mut self, slot: usize, left: &mut [f32], right: &mut [f32], p: &[f32; crate::MAX_SLOT_PARAMS], route: u8) {
        let eqs = &mut self.eq_state[slot.min(BLOCK_COUNT - 1)];
        let sr_u = self.sample_rate.max(44_100);
        let key = [
            0x5045_5135_u32,
            p[0].to_bits(), p[1].to_bits(), p[2].to_bits(), p[3].to_bits(),
            p[4].to_bits(), p[5].to_bits(), p[6].to_bits(), p[7].to_bits(),
            p[8].to_bits(), p[9].to_bits(), p[10].to_bits(), p[11].to_bits(),
            p[12].to_bits(), p[13].to_bits(), p[14].to_bits(), p[15].to_bits(),
            p[16].to_bits(), p[17].to_bits() ^ sr_u.rotate_left(7),
        ];
        if eqs.cached_key != key {
            let (coeffs, flags, lvl) = peq5_coeffs_and_flags(p, sr_u as f32);
            eqs.cached_coeffs = coeffs;
            eqs.cached_flags = flags;
            eqs.cached_lvl = lvl;
            eqs.cached_key = key;
        }
        let flags = eqs.cached_flags;
        if (flags & 0x80) != 0 {
            eqs.l = [BiquadState::zeroed(); 7];
            eqs.r = [BiquadState::zeroed(); 7];
            return;
        }
        let coeffs = &eqs.cached_coeffs;
        let lvl_g = eqs.cached_lvl;
        let scale_lvl = (lvl_g - 1.0).abs() > 1.0e-5;
        let mut active_idx = [0u8; 7];
        let mut active_n = 0usize;
        for b in 0..7u8 {
            if (flags & (1u8 << b)) != 0 {
                active_idx[active_n] = b;
                active_n += 1;
            }
        }
        #[cfg_attr(target_os = "none", unsafe(link_section = ".text.itcm_dsp"))]
        #[inline(always)]
        fn apply_peq_ch(
            buf: &mut [f32],
            st: &mut [BiquadState; 7],
            coeffs: &[[f32; 5]; 7],
            active_idx: &[u8; 7],
            active_n: usize,
            lvl_g: f32,
            scale_lvl: bool,
        ) {
            let mut i = 0usize;
            while i + 3 <= active_n {
                let (i0, i1, i2) = (active_idx[i] as usize, active_idx[i + 1] as usize, active_idx[i + 2] as usize);
                let g = if i + 3 == active_n && scale_lvl { lvl_g } else { 1.0 };
                let (lo, rest) = st.split_at_mut(i1);
                let (mid, hi) = rest.split_at_mut(i2 - i1);
                BiquadState::process_block_3(buf, &mut lo[i0], coeffs[i0], &mut mid[0], coeffs[i1], &mut hi[0], coeffs[i2], g);
                i += 3;
            }
            let rem_gain_done = i == active_n && active_n > 0 && scale_lvl && (active_n % 3 == 0);
            while i < active_n {
                st[active_idx[i] as usize].process_block(buf, coeffs[active_idx[i] as usize]);
                i += 1;
            }
            if scale_lvl && !rem_gain_done {
                for s in buf.iter_mut() {
                    *s *= lvl_g;
                }
            }
        }
        if route != 2 {
            apply_peq_ch(left, &mut eqs.l, coeffs, &active_idx, active_n, lvl_g, scale_lvl);
        }
        if route != 1 {
            apply_peq_ch(right, &mut eqs.r, coeffs, &active_idx, active_n, lvl_g, scale_lvl);
        }
    }

    /// 7-Band Pedal Graphic EQ (`Sculpt 7G`: 100..6.4kHz, `LowSculpt 7B`: 50..10kHz) + Level (`±15 dB`).
    #[inline(never)]
    fn run_geq7_stereo(&mut self, slot: usize, is_bass: bool, left: &mut [f32], right: &mut [f32], p: &[f32; crate::MAX_SLOT_PARAMS], route: u8) {
        const GTR_FREQS: [f32; 7] = [100.0, 200.0, 400.0, 800.0, 1600.0, 3200.0, 6400.0];
        const BASS_FREQS: [f32; 7] = [50.0, 120.0, 400.0, 500.0, 800.0, 4500.0, 10000.0];
        let eqs = &mut self.eq_state[slot.min(BLOCK_COUNT - 1)];
        let sr_u = self.sample_rate.max(44_100);
        let key = [
            if is_bass { 0x67B7_u32 } else { 0x67A7_u32 },
            p[0].to_bits(), p[1].to_bits(), p[2].to_bits(), p[3].to_bits(),
            p[4].to_bits(), p[5].to_bits(), p[6].to_bits(), p[7].to_bits(),
            sr_u, 0, 0, 0, 0, 0, 0, 0, 0, 0,
        ];
        if eqs.cached_key != key {
            let freqs = if is_bass { &BASS_FREQS } else { &GTR_FREQS };
            let band_q = if is_bass { 1.5 } else { 1.6 };
            let sr = sr_u as f32;
            const ID: [f32; 5] = [1.0, 0.0, 0.0, 0.0, 0.0];
            let mut active_mask = 0u8;
            for b in 0..7 {
                let g_db = if p[b].is_finite() { p[b].clamp(-15.0, 15.0) } else { 0.0 };
                if g_db.abs() > 0.05 {
                    active_mask |= 1u8 << b;
                    eqs.cached_coeffs[b] = if b == 6 {
                        // Place high-shelf transition below labeled top band (`* 0.56`, `Q=0.9`)
                        // so the shelf achieves full rated boost (`±12 dB`) right at `6.4 kHz` / `10 kHz`.
                        biquad_high_shelf_q(freqs[6] * 0.56, g_db, 0.9, sr)
                    } else {
                        biquad_peaking(freqs[b], g_db, band_q, sr)
                    };
                } else {
                    eqs.cached_coeffs[b] = ID;
                }
            }
            let lvl_db = if p[7].is_finite() { p[7].clamp(-15.0, 15.0) } else { 0.0 };
            eqs.cached_lvl = exp10_db(lvl_db);
            let flat = active_mask == 0 && lvl_db.abs() <= 0.05;
            eqs.cached_flags = active_mask | (u8::from(flat) << 7);
            eqs.cached_key = key;
        }
        let flags = eqs.cached_flags;
        if (flags & 0x80) != 0 {
            eqs.l = [BiquadState::zeroed(); 7];
            eqs.r = [BiquadState::zeroed(); 7];
            return;
        }
        let coeffs = eqs.cached_coeffs;
        let lvl_g = eqs.cached_lvl;
        let scale_lvl = (lvl_g - 1.0).abs() > 1.0e-5;
        let apply_ch = |buf: &mut [f32], st: &mut [BiquadState; 7]| {
            for b in 0..7 {
                if (flags & (1u8 << b)) != 0 {
                    st[b].process_block(buf, coeffs[b]);
                }
            }
            if scale_lvl {
                for s in buf.iter_mut() {
                    *s *= lvl_g;
                }
            }
        };
        if route != 2 {
            apply_ch(left, &mut eqs.l);
        }
        if route != 1 {
            apply_ch(right, &mut eqs.r);
        }
    }

    /// Dedicated Dual-Amp Mix (`CAT_AMP_MIX = 12`): runs parallel Source A + Source B (Whitebox Amps
    /// and/or two simultaneous NAM A2-Lite captures), auto-aligns oversampling group delay, and sums cleanly.
    #[cfg_attr(target_os = "none", unsafe(link_section = ".text.itcm_dsp"))]
    fn run_amp_mix_stereo(
        &mut self,
        left: &mut [f32],
        right: &mut [f32],
        p: &[f32; crate::MAX_SLOT_PARAMS],
        route: u8,
    ) -> (u32, u32) {
        #[inline]
        fn branch_os_delay_samples(sel: usize) -> f32 {
            if sel >= 8 {
                0.0
            } else {
                match sel {
                    2 | 4 | 6 | 7 => 2.6916,
                    _ => 1.7944,
                }
            }
        }
        #[inline]
        fn build_wb_params(src: usize, gain: f32, level: f32, bass: f32, mid: f32, treb: f32) -> [f32; crate::MAX_SLOT_PARAMS] {
            let mut amp_p = crate::default_params_for_effect(crate::effect_id_for_model(4, src), 4);
            amp_p[0] = gain;
            amp_p[1] = level;
            amp_p[2] = bass;
            amp_p[3] = mid;
            amp_p[4] = treb;
            amp_p[crate::amp_cab_match_param_idx(src)] = 1.0;
            amp_p
        }

        let n = left.len().min(right.len()).min(64);
        if n == 0 {
            return (0, 0);
        }
        let clamp_pct = |v: f32, def: f32| if v.is_finite() { v.clamp(0.0, 100.0) } else { def };
        let max_src = (7 + crate::NAM_BANK) as f32;
        let src_a = if p[0].is_finite() { (p[0].clamp(0.0, max_src) + 0.5) as usize } else { 0 };
        let a_gain = clamp_pct(p[1], 50.0);
        let a_level = clamp_pct(p[2], 50.0);
        let a_bass = clamp_pct(p[3], 50.0);
        let a_mid = clamp_pct(p[4], 50.0);
        let a_treb = clamp_pct(p[5], 50.0);

        let src_b = if p[6].is_finite() { (p[6].clamp(0.0, max_src) + 0.5) as usize } else { 2 };
        let b_gain = clamp_pct(p[7], 55.0);
        let b_level = clamp_pct(p[8], 50.0);
        let b_bass = clamp_pct(p[9], 50.0);
        let b_mid = clamp_pct(p[10], 50.0);
        let b_treb = clamp_pct(p[11], 50.0);

        let blend_tgt = norm_0_100(p[12]);
        let align_ms = if p[13].is_finite() { p[13].clamp(0.0, 5.0) } else { 0.0 };
        let flags = if p[14].is_finite() { (p[14].clamp(0.0, 3.0) + 0.5) as u8 } else { 0 };
        let phase_inv = if (flags & 1) != 0 { -1.0f32 } else { 1.0f32 };
        let stereo_pan = (flags & 2) != 0;
        let series_mode = p[15].is_finite() && p[15] >= 0.5;

        if self.amp_mix_blend_smooth < 0.0 {
            self.amp_mix_blend_smooth = blend_tgt;
        }
        self.amp_mix_nam_guarded = false;

        let mut path_a = [0.0f32; 64];
        let mut path_b = [0.0f32; 64];
        for i in 0..n {
            let mono = 0.5 * (left[i] + right[i]);
            path_a[i] = mono;
            path_b[i] = mono;
        }

        let run_a = series_mode
            || stereo_pan
            || !(blend_tgt >= 0.999 && self.amp_mix_blend_smooth >= 0.999);
        let run_b = series_mode
            || stereo_pan
            || !(blend_tgt <= 0.001 && self.amp_mix_blend_smooth <= 0.001);

        let sr = self.sample_rate.max(44_100) as f32;
        let t_wb0 = dwt_cyccnt_inline();

        if !run_a {
            path_a[..n].fill(0.0);
        } else if src_a < 8 {
            let amp_a_params = build_wb_params(src_a, a_gain, a_level, a_bass, a_mid, a_treb);
            self.whitebox
                .process_builtin_channel_block(0, src_a, 0, &mut path_a[..n], &amp_a_params);
        } else if self.active_nam_ref().loaded {
            let pre_g = nam_gain_knob_to_linear(a_gain * 0.1);
            if pre_g <= 0.0 || a_level <= 0.1 {
                path_a[..n].fill(0.0);
            } else {
                let (in_cal, out_cal) = self.active_nam_ref().calibration_scales(12.0, 0.0, true);
                let is_a2 = self.active_nam_ref().is_a2_lite;
                Self::apply_nam_ood_guard(&mut self.nam_ood_env[4], &mut path_a[..n], in_cal * pre_g, is_a2);
                self.active_nam_mut().process_block_with_scale(&mut path_a[..n], 1.0);
                self.apply_nam_tonestack_ch(
                    &mut path_a[..n],
                    2,
                    [
                        (a_bass * 0.1).clamp(0.0, 10.0),
                        (a_mid * 0.1).clamp(0.0, 10.0),
                        (a_treb * 0.1).clamp(0.0, 10.0),
                    ],
                );
                let out_g = exp10_db((a_level - 50.0) * 0.4) * out_cal;
                for s in &mut path_a[..n] {
                    *s *= out_g;
                }
            }
        }

        if series_mode {
            path_b[..n].copy_from_slice(&path_a[..n]);
        }

        if !run_b {
            path_b[..n].fill(0.0);
        } else if src_b < 8 {
            let amp_b_params = build_wb_params(src_b, b_gain, b_level, b_bass, b_mid, b_treb);
            self.whitebox
                .process_builtin_channel_block(2, src_b, 0, &mut path_b[..n], &amp_b_params);
        } else if self.hot_lines.get_mut().nam_b.loaded {
            let pre_g = nam_gain_knob_to_linear(b_gain * 0.1);
            if pre_g <= 0.0 || b_level <= 0.1 {
                path_b[..n].fill(0.0);
            } else {
                let out_g = {
                    let env_b = &mut self.nam_ood_env[5];
                    let hot = self.hot_lines.get_mut();
                    let (in_cal, out_cal) = hot.nam_b.calibration_scales(12.0, 0.0, true);
                    let is_a2 = hot.nam_b.is_a2_lite;
                    Self::apply_nam_ood_guard(env_b, &mut path_b[..n], in_cal * pre_g, is_a2);
                    hot.nam_b.process_block_with_scale(&mut path_b[..n], 1.0);
                    exp10_db((b_level - 50.0) * 0.4) * out_cal
                };
                self.apply_nam_tonestack_ch(
                    &mut path_b[..n],
                    3,
                    [
                        (b_bass * 0.1).clamp(0.0, 10.0),
                        (b_mid * 0.1).clamp(0.0, 10.0),
                        (b_treb * 0.1).clamp(0.0, 10.0),
                    ],
                );
                for s in &mut path_b[..n] {
                    *s *= out_g;
                }
            }
        }
        let wb_cyc = dwt_cyccnt_inline().wrapping_sub(t_wb0);

        if series_mode {
            for i in 0..n {
                let y = path_b[i] * phase_inv;
                let s = if y.is_finite() { y } else { 0.0 };
                if route != 2 {
                    left[i] = s;
                }
                if route != 1 {
                    right[i] = s;
                }
            }
            return (wb_cyc, 0);
        }

        let lat_a = branch_os_delay_samples(src_a);
        let lat_b = branch_os_delay_samples(src_b);
        let max_lat = lat_a.max(lat_b);
        let delay_a = (max_lat - lat_a).clamp(0.0, 248.0);
        let delay_b = ((max_lat - lat_b) + align_ms * 0.001 * sr).clamp(0.0, 248.0);

        let lines = self.fx_lines.get_mut();
        let mut a_idx = self.amp_mix_align_a_idx;
        let mut b_idx = self.amp_mix_align_idx;
        let mut bl = self.amp_mix_blend_smooth;

        for i in 0..n {
            bl = flush_denorm(bl + 0.015 * (blend_tgt - bl));
            lines.amp_mix_align_a_buf[a_idx] = path_a[i];
            let a_aligned = if delay_a < 0.01 {
                path_a[i]
            } else {
                read_cubic_hermite_pow2::<_, 255>(&lines.amp_mix_align_a_buf, a_idx, delay_a)
            };
            a_idx = (a_idx + 1) & 255;

            let b_raw = path_b[i] * phase_inv;
            lines.amp_mix_align_buf[b_idx] = b_raw;
            let b_delayed = if delay_b < 0.01 {
                b_raw
            } else {
                read_cubic_hermite_pow2::<_, 255>(&lines.amp_mix_align_buf, b_idx, delay_b)
            };
            b_idx = (b_idx + 1) & 255;

            let (out_l, out_r) = if stereo_pan {
                let a_pan = (2.0 * (1.0 - bl)).min(1.0);
                let b_pan = (2.0 * bl).min(1.0);
                (a_aligned * a_pan, b_delayed * b_pan)
            } else {
                let a_wt = 0.5 * ((1.0 - bl) + fast_cos_rad(bl * core::f32::consts::FRAC_PI_2));
                let b_wt = 0.5 * (bl + fast_sin_rad(bl * core::f32::consts::FRAC_PI_2));
                let mono_out = a_aligned * a_wt + b_delayed * b_wt;
                (mono_out, mono_out)
            };
            if route != 2 {
                left[i] = out_l;
            }
            if route != 1 {
                right[i] = out_r;
            }
        }
        self.amp_mix_align_a_idx = a_idx;
        self.amp_mix_align_idx = b_idx;
        self.amp_mix_blend_smooth = bl;
        (wb_cyc, 0)
    }

    fn active_amp_cab_load(&self) -> Option<(BuiltinAmpId, ReactiveCabLoad)> {
        for (i, s) in self.slots.iter().enumerate() {
            if !s.enabled || crate::is_effect_empty(s.effect_id) {
                continue;
            }
            let cat = effect_category_from_id(s.effect_id, i);
            if cat == 4 {
                let model = effect_model_from_id(s.effect_id, i);
                let amp = BuiltinAmpId::from_usize(model);
                let cab_match_idx = crate::amp_cab_match_param_idx(model);
                let load = crate::whitebox::cab_load_for_match_param(amp, s.params[cab_match_idx]);
                return Some((amp, load));
            } else if cat == 12 {
                let max_src = (7 + crate::NAM_BANK) as f32;
                let src_a = if s.params[0].is_finite() {
                    (s.params[0].clamp(0.0, max_src) + 0.5) as usize
                } else {
                    0
                };
                let src_b = if s.params[6].is_finite() {
                    (s.params[6].clamp(0.0, max_src) + 0.5) as usize
                } else {
                    2
                };
                let mix = if s.params[12].is_finite() { s.params[12] } else { 50.0 };
                let chosen = if mix >= 50.0 && src_b < 8 {
                    Some(src_b)
                } else if src_a < 8 {
                    Some(src_a)
                } else if src_b < 8 {
                    Some(src_b)
                } else {
                    None
                };
                if let Some(m) = chosen {
                    return Some((BuiltinAmpId::from_usize(m), ReactiveCabLoad::Matched));
                }
            }
        }
        None
    }

    /// Physical Whitebox Cab + Dual Studio Mic (`Mic A` + `Mic B`) simulation (built-in `IR Slot = 0`)
    /// or zero-latency minimum-phase FIR User IR loader (`IR Slot = 1..10`), followed by Lo/Hi Cut
    /// and Studio Room Mic ambience (`p[14]` in built-in mode).
    #[cfg_attr(target_os = "none", unsafe(link_section = ".text.itcm_dsp"))]
    fn run_cab_fir(&mut self, left: &mut [f32], right: &mut [f32], p: &[f32], route: u8) {
        let level_base = (p[0].clamp(0.0, 100.0) / 50.0) * 0.85;
        let n = left.len().min(right.len()).min(64);
        let active_taps = (self.ir_taps as usize).clamp(64, MAX_IR_TAPS);
        if n == 0 || self.ir_taps == 0 {
            return;
        }
        let sr = self.sample_rate.max(44_100) as f32;
        let lo_hz = if p[1].is_finite() { p[1].clamp(20.0, 2000.0) } else { 80.0 };
        let hi_raw = if !p[2].is_finite() || p[2] < 200.0 { 16_000.0 } else { p[2] };
        let hi_hz = hi_raw.clamp(2000.0, 20_000.0);
        let lo_omega = TAU * lo_hz / sr;
        let hi_omega = TAU * hi_hz / sr;
        let lo_alpha = if lo_hz <= 20.5 {
            0.0
        } else {
            (1.0 - exp2_f32(-lo_omega * core::f32::consts::LOG2_E)).clamp(0.001, 0.35)
        };
        let hi_alpha = if hi_hz >= 19_500.0 {
            1.0
        } else {
            (1.0 - exp2_f32(-hi_omega * core::f32::consts::LOG2_E)).clamp(0.10, 0.999)
        };

        let do_l = route != 2 && !self.no_cab_left;
        let do_r = route != 1 && !self.no_cab_right;
        let cab_stereo = p[crate::CAB_MODE_PARAM_IDX].is_finite() && p[crate::CAB_MODE_PARAM_IDX] >= 0.5;
        let force_mono = !cab_stereo && do_l && do_r;
        if force_mono && left[..n] != right[..n] {
            for i in 0..n {
                let m = 0.5 * (left[i] + right[i]);
                left[i] = m;
                right[i] = m;
            }
        }

        let ir_slot = if p[crate::CAB_IR_SLOT_PARAM_IDX].is_finite() {
            (p[crate::CAB_IR_SLOT_PARAM_IDX].clamp(0.0, crate::CAB_IR_BANK as f32) + 0.5) as usize
        } else {
            0
        };
        let use_whitebox = !self.cab_has_user_ir && ir_slot == 0;

        if use_whitebox {
            let clamp_unit = |v: f32, def: f32| if v.is_finite() { v.clamp(0.0, 100.0) * 0.01 } else { def };
            let cab_raw = if p[6].is_finite() && p[6] <= 7.5 {
                (p[6].max(0.0) + 0.5) as u8
            } else {
                0
            };
            let mic_a_raw = if p[7].is_finite() && p[7] <= 3.5 {
                (p[7].max(0.0) + 0.5) as u8
            } else {
                0
            };
            let mic_b_raw = if p[10].is_finite() && p[10] <= 3.5 {
                (p[10].max(0.0) + 0.5) as u8
            } else {
                1
            };
            let flags = if p[13].is_finite() { (p[13].clamp(0.0, 7.0) + 0.5) as u8 } else { 0 };
            let active_amp = self.active_amp_cab_load();
            let cfg = crate::cab_sim::DualMicCabConfig {
                cab: WhiteboxCabId::from_u8(cab_raw).resolve(active_amp),
                mic_a: CabMicModel::from_u8(mic_a_raw),
                vol_a: clamp_unit(p[4], 0.80),
                pos_a: clamp_unit(p[8], 0.25),
                dist_a: clamp_unit(p[9], 0.20),
                off_axis_a: (flags & 1) != 0,
                mic_b: CabMicModel::from_u8(mic_b_raw),
                vol_b: clamp_unit(p[5], 0.50),
                pos_b: clamp_unit(p[11], 0.55),
                dist_b: clamp_unit(p[12], 0.30),
                off_axis_b: (flags & 2) != 0,
                phase_b_inv: (flags & 4) != 0,
            };
            if force_mono {
                self.cab_sim.sync_r_from_l();
            }
            let deduped = {
                let lines = self.fx_lines.get_mut();
                self.cab_sim.process_dual_mic(
                    &cfg,
                    level_base,
                    sr,
                    &mut left[..n],
                    &mut right[..n],
                    &mut lines.cab_baffle_l,
                    &mut lines.cab_baffle_r,
                    do_l,
                    do_r,
                )
            };
            let room_mix = if p[14].is_finite() { p[14].clamp(0.0, 100.0) * 0.01 } else { 0.15 };
            if force_mono || (deduped && (self.cab_lo_l - self.cab_lo_r).abs() < 1e-6 && (self.cab_hi_l - self.cab_hi_r).abs() < 1e-6) {
                apply_cab_filters(&mut left[..n], &mut self.cab_lo_l, &mut self.cab_hi_l, lo_alpha, hi_alpha);
                self.cab_lo_r = self.cab_lo_l;
                self.cab_hi_r = self.cab_hi_l;
                if force_mono {
                    let lines = self.fx_lines.get_mut();
                    self.cab_sim.process_room_mic(
                        &mut left[..n],
                        &mut right[..n],
                        &mut lines.cab_room_er_l,
                        &mut lines.cab_room_er_r,
                        &mut lines.cab_room_fdn,
                        room_mix,
                        0.42,
                        CabRoomType::LiveRoom,
                        sr,
                        true,
                        false,
                    );
                    right[..n].copy_from_slice(&left[..n]);
                    self.cab_last_deduped = true;
                } else {
                    right[..n].copy_from_slice(&left[..n]);
                    let lines = self.fx_lines.get_mut();
                    self.cab_sim.process_room_mic(
                        &mut left[..n],
                        &mut right[..n],
                        &mut lines.cab_room_er_l,
                        &mut lines.cab_room_er_r,
                        &mut lines.cab_room_fdn,
                        room_mix,
                        0.42,
                        CabRoomType::LiveRoom,
                        sr,
                        do_l,
                        do_r,
                    );
                    self.cab_last_deduped = left[..n] == right[..n];
                }
            } else {
                self.cab_last_deduped = false;
                if do_l {
                    apply_cab_filters(&mut left[..n], &mut self.cab_lo_l, &mut self.cab_hi_l, lo_alpha, hi_alpha);
                }
                if do_r {
                    apply_cab_filters(&mut right[..n], &mut self.cab_lo_r, &mut self.cab_hi_r, lo_alpha, hi_alpha);
                }
                let lines = self.fx_lines.get_mut();
                self.cab_sim.process_room_mic(
                    &mut left[..n],
                    &mut right[..n],
                    &mut lines.cab_room_er_l,
                    &mut lines.cab_room_er_r,
                    &mut lines.cab_room_fdn,
                    room_mix,
                    0.42,
                    CabRoomType::LiveRoom,
                    sr,
                    do_l,
                    do_r,
                );
            }
            return;
        }

        let level = level_base;
        if self.cab_is_nam && self.run_cab_nam_block(left, right, n, do_l, do_r, level, lo_alpha, hi_alpha) {
            return;
        }

        let is_stereo_ir = self.cab_is_stereo_ir;
        let mut did_upols = false;
            if n == IR_PART_LEN {
                did_upols = true;
                if !self.ir_fft_ready {
                    self.rebuild_ir_partitions();
                }
                let eff_taps = if self.ir_dyn_taps >= 256 {
                    (self.ir_dyn_taps as usize).min(active_taps)
                } else {
                    active_taps
                };
                let num_parts = (eff_taps / IR_PART_LEN).clamp(4, IR_MAX_PARTS);
                let prev_parts = self.ir_dyn_prev_parts as usize;
                let xfade_from = if prev_parts != 0 && prev_parts != num_parts {
                    Some(prev_parts.clamp(4, IR_MAX_PARTS))
                } else {
                    None
                };
                self.ir_dyn_prev_parts = num_parts as u8;

                let input_is_mono = do_l && do_r && left[..n] == right[..n];
                if force_mono
                    || (!is_stereo_ir
                        && input_is_mono
                        && self.ir_fdl_r_synced
                        && (self.cab_lo_l - self.cab_lo_r).abs() < 1e-6
                        && (self.cab_hi_l - self.cab_hi_r).abs() < 1e-6)
                {
                    let hot = self.hot_lines.get_mut();
                    let written_head = upols_convolve_channel(
                        &mut self.ir_prev_in_l,
                        &mut hot.ir_fdl_l,
                        &hot.ir_part_fft,
                        &mut self.ir_fdl_head_l,
                        num_parts,
                        xfade_from,
                        &mut left[..n],
                        level,
                    );
                    hot.ir_fdl_r[written_head] = hot.ir_fdl_l[written_head];
                    self.ir_prev_in_r = self.ir_prev_in_l;
                    self.ir_fdl_head_r = self.ir_fdl_head_l;
                    self.ir_fdl_r_synced = !is_stereo_ir;
                    apply_cab_filters(&mut left[..n], &mut self.cab_lo_l, &mut self.cab_hi_l, lo_alpha, hi_alpha);
                    self.cab_lo_r = self.cab_lo_l;
                    self.cab_hi_r = self.cab_hi_l;
                    right[..n].copy_from_slice(&left[..n]);
                    self.cab_last_deduped = true;
                } else {
                    self.ir_fdl_r_synced = false;
                    self.cab_last_deduped = false;
                    if !input_is_mono || is_stereo_ir {
                        self.ir_mono_streak = 0;
                    }
                    let hot = self.hot_lines.get_mut();
                    let lines = if is_stereo_ir {
                        Some(self.fx_lines.get_mut())
                    } else {
                        None
                    };
                    if do_l {
                        let _ = upols_convolve_channel(
                            &mut self.ir_prev_in_l,
                            &mut hot.ir_fdl_l,
                            &hot.ir_part_fft,
                            &mut self.ir_fdl_head_l,
                            num_parts,
                            xfade_from,
                            &mut left[..n],
                            level,
                        );
                        apply_cab_filters(&mut left[..n], &mut self.cab_lo_l, &mut self.cab_hi_l, lo_alpha, hi_alpha);
                    }
                    if do_r {
                        let part_r = if let Some(l) = lines.as_ref() {
                            &l.ir_part_fft_r
                        } else {
                            &hot.ir_part_fft
                        };
                        let _ = upols_convolve_channel(
                            &mut self.ir_prev_in_r,
                            &mut hot.ir_fdl_r,
                            part_r,
                            &mut self.ir_fdl_head_r,
                            num_parts,
                            xfade_from,
                            &mut right[..n],
                            level,
                        );
                        apply_cab_filters(&mut right[..n], &mut self.cab_lo_r, &mut self.cab_hi_r, lo_alpha, hi_alpha);
                    }
                    if input_is_mono && !is_stereo_ir {
                        self.ir_mono_streak = self.ir_mono_streak.saturating_add(1);
                        if self.ir_mono_streak >= IR_MAX_PARTS as u8
                            && (self.cab_lo_l - self.cab_lo_r).abs() < 1e-6
                            && (self.cab_hi_l - self.cab_hi_r).abs() < 1e-6
                        {
                            if self.ir_fdl_head_l != self.ir_fdl_head_r {
                                hot.ir_fdl_r = hot.ir_fdl_l;
                                self.ir_fdl_head_r = self.ir_fdl_head_l;
                            }
                            self.ir_prev_in_r = self.ir_prev_in_l;
                            self.ir_fdl_r_synced = true;
                        }
                    }
                }
            }

            if !did_upols {
                self.run_cab_fir_direct_fallback(
                    left,
                    right,
                    n,
                    active_taps,
                    force_mono,
                    is_stereo_ir,
                    do_l,
                    do_r,
                    level,
                    lo_alpha,
                    hi_alpha,
                );
            }

        // Studio Room Mic ambience disabled for User IR mode (parameters 4..=14 disabled)
    }

    #[allow(clippy::too_many_arguments)]
    #[inline(never)]
    fn run_cab_nam_block(
        &mut self,
        left: &mut [f32],
        right: &mut [f32],
        n: usize,
        do_l: bool,
        do_r: bool,
        level: f32,
        lo_alpha: f32,
        hi_alpha: f32,
    ) -> bool {
        let mut env_cab = self.nam_ood_env[6];
        let lines = self.fx_lines.get_mut();
        if !lines.cab_nam.loaded {
            return false;
        }
        let mut sum_mono = false;
        if do_l && do_r && left[..n] != right[..n] {
            for i in 0..n {
                left[i] = 0.5 * (left[i] + right[i]);
            }
            sum_mono = true;
        }
        let in_s = lines.cab_nam.input_gain;
        let out_s = lines.cab_nam.output_gain * level;
        let is_a2 = lines.cab_nam.is_a2_lite;
        if do_l || sum_mono {
            Self::apply_nam_ood_guard(&mut env_cab, &mut left[..n], in_s, is_a2);
            lines.cab_nam.process_block_with_scale(&mut left[..n], 1.0);
            for s in &mut left[..n] {
                *s *= out_s;
            }
            apply_cab_filters(&mut left[..n], &mut self.cab_lo_l, &mut self.cab_hi_l, lo_alpha, hi_alpha);
            if do_r {
                right[..n].copy_from_slice(&left[..n]);
                self.cab_lo_r = self.cab_lo_l;
                self.cab_hi_r = self.cab_hi_l;
            }
        } else if do_r {
            Self::apply_nam_ood_guard(&mut env_cab, &mut right[..n], in_s, is_a2);
            lines.cab_nam.process_block_with_scale(&mut right[..n], 1.0);
            for s in &mut right[..n] {
                *s *= out_s;
            }
            apply_cab_filters(&mut right[..n], &mut self.cab_lo_r, &mut self.cab_hi_r, lo_alpha, hi_alpha);
        }
        self.nam_ood_env[6] = env_cab;
        self.cab_last_deduped = do_l && do_r;
        true
    }

    #[allow(clippy::too_many_arguments)]
    #[inline(never)]
    fn run_cab_fir_direct_fallback(
        &mut self,
        left: &mut [f32],
        right: &mut [f32],
        n: usize,
        active_taps: usize,
        force_mono: bool,
        is_stereo_ir: bool,
        do_l: bool,
        do_r: bool,
        level: f32,
        lo_alpha: f32,
        hi_alpha: f32,
    ) {
        let taps = active_taps & !3;
        let start = MAX_IR_TAPS - taps;
        let lines = self.fx_lines.get_mut();
        if force_mono
            || (!is_stereo_ir
                && do_l
                && do_r
                && left[..n] == right[..n]
                && lines.ir_hist_l[start..MAX_IR_TAPS] == lines.ir_hist_r[start..MAX_IR_TAPS]
                && (self.cab_lo_l - self.cab_lo_r).abs() < 1e-6
                && (self.cab_hi_l - self.cab_hi_r).abs() < 1e-6)
        {
            convolve_fir_channel(
                &mut lines.ir_hist_l,
                &lines.ir_coeffs_rev,
                active_taps,
                &mut left[..n],
                level,
            );
            apply_cab_filters(&mut left[..n], &mut self.cab_lo_l, &mut self.cab_hi_l, lo_alpha, hi_alpha);
            lines.ir_hist_r[start..MAX_IR_TAPS].copy_from_slice(&lines.ir_hist_l[start..MAX_IR_TAPS]);
            self.cab_lo_r = self.cab_lo_l;
            self.cab_hi_r = self.cab_hi_l;
            right[..n].copy_from_slice(&left[..n]);
            self.cab_last_deduped = true;
        } else {
            self.cab_last_deduped = false;
            if do_l {
                convolve_fir_channel(
                    &mut lines.ir_hist_l,
                    &lines.ir_coeffs_rev,
                    active_taps,
                    &mut left[..n],
                    level,
                );
                apply_cab_filters(&mut left[..n], &mut self.cab_lo_l, &mut self.cab_hi_l, lo_alpha, hi_alpha);
            }
            if do_r {
                let coeffs_r = if is_stereo_ir {
                    &lines.ir_coeffs_rev_r
                } else {
                    &lines.ir_coeffs_rev
                };
                convolve_fir_channel(
                    &mut lines.ir_hist_r,
                    coeffs_r,
                    active_taps,
                    &mut right[..n],
                    level,
                );
                apply_cab_filters(&mut right[..n], &mut self.cab_lo_r, &mut self.cab_hi_r, lo_alpha, hi_alpha);
            }
        }
    }

    /// Pro Stereo Modulation Suite: `0=Tri-Chorus`, `1=Detune/Symphonic`, `2=Optical Tremolo`,
    /// `3=Thru-Zero Flanger`, `4=Analog Phaser (4/6/8-stage)`, `5=Harmonic Tremolo`, `6=Studio Rotary`.
    #[allow(clippy::too_many_arguments)]
    #[cfg_attr(target_os = "none", unsafe(link_section = ".text.itcm_dsp"))]
    fn run_stereo_mod(
        &mut self,
        slot: usize,
        model: usize,
        bank: usize,
        left: &mut [f32],
        right: &mut [f32],
        p: &[f32],
        route: u8,
    ) {
        if model == 7 {
            self.run_pitch_bend_stereo(bank, left, right, p, route);
            return;
        }
        let mod_stereo = p[crate::MOD_STEREO_PARAM_IDX].is_finite()
            && p[crate::MOD_STEREO_PARAM_IDX] >= 0.5;
        if !mod_stereo && route == 0 {
            self.run_mono_mod(slot, model, bank, left, right, p);
            return;
        }
        let sr = self.sample_rate.max(44_100) as f32;
        let mix_tgt = norm_0_100(p[0]);
        let rate_tgt = if p[1].is_finite() { p[1].clamp(0.05, 10.0) } else { 1.1 };
        let depth_tgt = norm_0_100(p[2]);
        let pre_ms = if p[3].is_finite() { p[3].clamp(0.0, 30.0) } else { 6.0 };
        let regen = if p[4].is_finite() { p[4].clamp(-95.0, 95.0) * 0.01 } else { 0.4 };
        let tone_hz = if p[5].is_finite() { p[5].clamp(800.0, 20000.0) } else { 9000.0 };
        let spread_ph = if p[6].is_finite() { p[6].clamp(0.0, 180.0) / 360.0 } else { 0.25 };
        let opt = if p[7].is_finite() { (p[7].clamp(0.0, 6.0) + 0.5) as usize } else { 0 };
        let opt2 = if p[8].is_finite() { (p[8].clamp(0.0, 2.0) + 0.5) as usize } else { 0 };

        if self.mod_mix_smooth[bank] < 0.0 {
            self.mod_mix_smooth[bank] = mix_tgt;
            self.mod_rate_smooth[bank] = rate_tgt;
            self.mod_depth_smooth[bank] = depth_tgt;
        }
        let inv_sr = 1.0 / sr;
        let tone_a = one_pole_hz_coeff(tone_hz, sr);
        let xover_a = one_pole_hz_coeff(800.0, sr);

        let hot = self.hot_lines.get_mut();
        let buf_l = &mut hot.mod_l[bank];
        let buf_r = &mut hot.mod_r[bank];
        let mut idx = self.mod_idx[bank];
        let mut ph = self.mod_phase[slot];
        let mut ph2 = self.mod_phase2[bank];
        let mut lpf_l = self.mod_lpf_l[bank];
        let mut lpf_r = self.mod_lpf_r[bank];
        let mut hp_l = self.mod_hp_l[bank];
        let mut hp_r = self.mod_hp_r[bank];
        let mut fb_l = self.phaser_fb_l[bank];
        let mut fb_r = self.phaser_fb_r[bank];
        let mut horn_hz = self.rotary_horn_hz[bank];
        let mut drum_hz = self.rotary_drum_hz[bank];
        let mut drum_ph = self.rotary_drum_phase[bank];
        let mut mix_s = self.mod_mix_smooth[bank];
        let mut rate_s = self.mod_rate_smooth[bank];
        let mut depth_s = self.mod_depth_smooth[bank];

        if model == 0 {
            // 0: Vintage Chorus (`0=Tri`, `1=Classic Cho`, `2=Classic Vib`, `3..6=Space I..IV`)
            let is_cls = opt == 1 || opt == 2;
            let is_spc = opt >= 3;
            let cls_vib = opt == 2;
            let eff_rate = match opt {
                3 => 0.25,
                4 => 0.42,
                5 => 0.62,
                6 => 0.88,
                _ => rate_tgt,
            };
            rate_s += 0.40 * (eff_rate - rate_s);
            let mod_inc = rate_s * inv_sr;
            let step_s = fast_sin(mod_inc);
            let step_c = fast_sin(wrap01_inc(mod_inc + 0.25));
            let mut lfo_s = fast_sin(ph);
            let mut lfo_c = fast_sin(wrap01_inc(ph + 0.25));
            let sp_off = if is_spc { 0.5 } else { spread_ph * 0.5 };
            let sp_s = fast_sin(sp_off);
            let sp_c = fast_sin(wrap01_inc(sp_off + 0.25));
            let base = if is_spc {
                (5.0 + (opt - 3) as f32 * 1.6) * 0.001 * sr
            } else if is_cls {
                (pre_ms * 0.6 + 4.5) * 0.001 * sr
            } else {
                (pre_ms + 3.5) * 0.001 * sr
            };
            let r_base = base + spread_ph * 0.004 * sr;
            let eff_tone_a = if is_cls {
                one_pole_hz_coeff(tone_hz.min(4800.0), sr)
            } else {
                one_pole_hz_coeff(tone_hz.min(7500.0), sr)
            };
            let spc_span_base = (0.0022 + (opt - 3) as f32 * 0.0012) * sr;
            let spc_cross = 0.25 + (opt - 3) as f32 * 0.12;
            let vib_span = 0.0072 * sr;
            let tri_span = 0.0055 * sr;
            const S120: f32 = 0.866_025_4;

            let steady_md = (mix_tgt - mix_s).abs() < 1e-5 && (depth_tgt - depth_s).abs() < 1e-5;
            if steady_md {
                mix_s = mix_tgt;
                depth_s = depth_tgt;
            }
            let calc_md = |m_s: f32, d_s: f32| -> (f32, f32, f32) {
                let sp = if is_spc {
                    spc_span_base * (0.45 + 0.55 * d_s)
                } else if cls_vib {
                    d_s * vib_span
                } else {
                    d_s * tri_span
                };
                let a = m_s * 1.15;
                let a2 = a * a;
                let dg = if cls_vib {
                    1.0 - m_s
                } else {
                    1.0 - 0.5 * a2 + 0.041_666_7 * a2 * a2
                };
                (sp, dg, m_s)
            };
            let (s_span, s_dry_g, s_wet_g) = calc_md(mix_s, depth_s);

            for (l, r) in left.iter_mut().zip(right.iter_mut()) {
                let (span, dry_g, wet_g) = if steady_md {
                    (s_span, s_dry_g, s_wet_g)
                } else {
                    mix_s += 0.01 * (mix_tgt - mix_s);
                    depth_s += 0.01 * (depth_tgt - depth_s);
                    calc_md(mix_s, depth_s)
                };
                let in_l = if route == 2 { 0.0 } else { *l };
                let in_r = if route == 1 { 0.0 } else { *r };
                let drv_l = if is_cls { fast_tanh(in_l * 1.15) * 0.92 } else { in_l };
                let drv_r = if is_cls { fast_tanh(in_r * 1.15) * 0.92 } else { in_r };
                buf_l[idx] = drv_l;
                buf_r[idx] = drv_r;

                let ns = lfo_s * step_c + lfo_c * step_s;
                let nc = lfo_c * step_c - lfo_s * step_s;
                lfo_s = ns;
                lfo_c = nc;

                if is_spc {
                    let dl = read_cubic_hermite_pow2::<_, MOD_BUF_MASK>(buf_l, idx, base + span * (0.5 + 0.5 * lfo_s));
                    let dr = read_cubic_hermite_pow2::<_, MOD_BUF_MASK>(buf_r, idx, base + span * (0.5 - 0.5 * lfo_s));
                    lpf_l = flush_denorm(lpf_l + eff_tone_a * (dl - spc_cross * dr - lpf_l));
                    lpf_r = flush_denorm(lpf_r + eff_tone_a * (dr - spc_cross * dl - lpf_r));
                    if route != 2 { *l = in_l * dry_g + lpf_l * wet_g; }
                    if route != 1 { *r = in_r * dry_g + lpf_r * wet_g; }
                } else if is_cls {
                    if route != 2 {
                        let wl = read_cubic_hermite_pow2::<_, MOD_BUF_MASK>(buf_l, idx, base + span * (0.5 + 0.5 * lfo_s));
                        lpf_l = flush_denorm(lpf_l + eff_tone_a * (wl - lpf_l));
                        *l = in_l * dry_g + lpf_l * wet_g;
                    }
                    if route != 1 {
                        let sr0 = lfo_s * sp_c + lfo_c * sp_s;
                        let wr = read_cubic_hermite_pow2::<_, MOD_BUF_MASK>(buf_r, idx, r_base + span * (0.5 - 0.5 * sr0));
                        lpf_r = flush_denorm(lpf_r + eff_tone_a * (wr - lpf_r));
                        *r = in_r * dry_g + lpf_r * wet_g;
                    }
                } else {
                    if route != 2 {
                        let v0 = 0.5 + 0.5 * lfo_s;
                        let v1 = 0.5 + 0.5 * (-0.5 * lfo_s + S120 * lfo_c);
                        let v2 = 0.5 + 0.5 * (-0.5 * lfo_s - S120 * lfo_c);
                        let sum_l = read_linear_pow2::<_, MOD_BUF_MASK>(buf_l, idx, base + span * v0)
                            + read_linear_pow2::<_, MOD_BUF_MASK>(buf_l, idx, base + span * v1)
                            + read_linear_pow2::<_, MOD_BUF_MASK>(buf_l, idx, base + span * v2);
                        lpf_l = flush_denorm(lpf_l + eff_tone_a * (sum_l * (1.0 / 3.0) - lpf_l));
                        *l = in_l * dry_g + lpf_l * wet_g;
                    }
                    if route != 1 {
                        let sr0 = lfo_s * sp_c + lfo_c * sp_s;
                        let cr0 = lfo_c * sp_c - lfo_s * sp_s;
                        let v0 = 0.5 + 0.5 * sr0;
                        let v1 = 0.5 + 0.5 * (-0.5 * sr0 + S120 * cr0);
                        let v2 = 0.5 + 0.5 * (-0.5 * sr0 - S120 * cr0);
                        let sum_r = read_linear_pow2::<_, MOD_BUF_MASK>(buf_r, idx, r_base + span * v0)
                            + read_linear_pow2::<_, MOD_BUF_MASK>(buf_r, idx, r_base + span * v1)
                            + read_linear_pow2::<_, MOD_BUF_MASK>(buf_r, idx, r_base + span * v2);
                        lpf_r = flush_denorm(lpf_r + eff_tone_a * (sum_r * (1.0 / 3.0) - lpf_r));
                        *r = in_r * dry_g + lpf_r * wet_g;
                    }
                }
                idx = (idx + 1) & MOD_BUF_MASK;
            }
            ph = wrap01_any(ph + mod_inc * (left.len() as f32));
        } else {
            let phaser_span_mult = if model == 4 { exp10_db(depth_s * 26.0) - 1.0 } else { 0.0 };
            for (l, r) in left.iter_mut().zip(right.iter_mut()) {
                mix_s += 0.01 * (mix_tgt - mix_s);
                rate_s += 0.008 * (rate_tgt - rate_s);
                depth_s += 0.01 * (depth_tgt - depth_s);

                let in_l = if route == 2 { 0.0 } else { *l };
                let in_r = if route == 1 { 0.0 } else { *r };

                match model {
                    // 1: Detune / Symphonic (`0=Dual ± micro-pitch`, `1=Symphonic 3-voice lush`)
                    1 => {
                        const GRAIN: f32 = 1536.0;
                        const INV_GRAIN: f32 = 1.0 / GRAIN;
                        let symph = opt != 0;
                        buf_l[idx] = in_l;
                        buf_r[idx] = in_r;
                        ph = wrap01_inc(ph + rate_s * inv_sr);
                        let cents_shift = (0.0015 + depth_s * if symph { 0.0185 } else { 0.0145 })
                            * (1.0 + if symph { 0.35 } else { 0.12 } * fast_sin(ph));
                        let adv = cents_shift.max(0.0005);
                        ph2 = wrap01_inc(ph2 + adv * INV_GRAIN);
                        let pre_samp = pre_ms * 0.001 * sr + 24.0;
                        let spread_k = 0.35 + 0.65 * (spread_ph * 2.0);
                        let u_a = ph2;
                        let u_b = wrap01_inc(ph2 + 0.5);
                        let w_a = 0.5 * (1.0 - fast_cos_rad(u_a * TAU));
                        let w_b = 1.0 - w_a;
                        let mut wl = read_cubic_hermite_pow2::<_, MOD_BUF_MASK>(buf_l, idx, pre_samp + u_a * GRAIN) * w_a
                            + read_cubic_hermite_pow2::<_, MOD_BUF_MASK>(buf_l, idx, pre_samp + u_b * GRAIN) * w_b;
                        let wr_up = read_cubic_hermite_pow2::<_, MOD_BUF_MASK>(buf_r, idx, pre_samp + (1.0 - u_a) * GRAIN) * w_a
                            + read_cubic_hermite_pow2::<_, MOD_BUF_MASK>(buf_r, idx, pre_samp + (1.0 - u_b) * GRAIN) * w_b;
                        let wr_dn = read_cubic_hermite_pow2::<_, MOD_BUF_MASK>(buf_r, idx, pre_samp + u_a * GRAIN) * w_a
                            + read_cubic_hermite_pow2::<_, MOD_BUF_MASK>(buf_r, idx, pre_samp + u_b * GRAIN) * w_b;
                        let mut wr = wr_dn * (1.0 - spread_k) + wr_up * spread_k;
                        if symph {
                            let c_tap = pre_samp + (sr * 0.0065) * (0.5 + 0.5 * fast_sin(ph + 0.33));
                            let sym_c = read_cubic_hermite_pow2::<_, MOD_BUF_MASK>(buf_l, idx, c_tap);
                            wl = wl * 0.68 + sym_c * 0.42;
                            wr = wr * 0.68 + sym_c * 0.42;
                        }
                        lpf_l = flush_denorm(lpf_l + tone_a * (wl - lpf_l));
                        lpf_r = flush_denorm(lpf_r + tone_a * (wr - lpf_r));
                        let wet_g = mix_s;
                        let dry_g = 1.0 - 0.35 * mix_s;
                        if route != 2 { *l = in_l * dry_g + lpf_l * wet_g; }
                        if route != 1 { *r = in_r * dry_g + lpf_r * wet_g; }
                    }
                    // 2: Optical / Bias Tremolo (`opt=Wave Sine/Tri/Square`, `opt2=0 Opto / 1 Bias`)
                    2 => {
                        ph = wrap01_inc(ph + rate_s * inv_sr);
                        let lfo_l = trem_wave_01(ph, opt);
                        let lfo_r = trem_wave_01(wrap01_inc(ph + spread_ph), opt);
                        let bulb_l = if opt2 == 0 { lfo_l * (0.65 + 0.35 * lfo_l) } else { lfo_l };
                        let bulb_r = if opt2 == 0 { lfo_r * (0.65 + 0.35 * lfo_r) } else { lfo_r };
                        let d = (mix_s * depth_s).clamp(0.0, 1.0);
                        let (yl, yr) = if opt2 != 0 {
                            // Tube Bias Tremolo: modulated bias grid sag adds warm 2nd-harmonic shimmer
                            let gl = 1.0 - d * bulb_l * 0.85;
                            let gr = 1.0 - d * bulb_r * 0.85;
                            let b_l = 0.14 * d * bulb_l;
                            let b_r = 0.14 * d * bulb_r;
                            (
                                (fast_tanh(in_l * gl * 1.15 + b_l) - fast_tanh(b_l)) * 0.92,
                                (fast_tanh(in_r * gr * 1.15 + b_r) - fast_tanh(b_r)) * 0.92,
                            )
                        } else {
                            (in_l * (1.0 - d * bulb_l), in_r * (1.0 - d * bulb_r))
                        };
                        lpf_l = flush_denorm(lpf_l + tone_a * (yl - lpf_l));
                        lpf_r = flush_denorm(lpf_r + tone_a * (yr - lpf_r));
                        if route != 2 { *l = lpf_l; }
                        if route != 1 { *r = lpf_r; }
                    }
                    // 3: Flanger (`opt=0 BBD`, `opt=1 Thru-Zero`, `opt=2 Filter Matrix`)
                    3 => {
                        ph = wrap01_inc(ph + rate_s * inv_sr);
                        let is_matrix = opt == 2;
                        let thru_zero = opt == 1;
                        let lfo_l = if is_matrix { depth_s } else { 0.5 + 0.5 * fast_sin(ph) };
                        let lfo_r = if is_matrix {
                            (depth_s * (0.82 + 0.36 * spread_ph)).clamp(0.0, 1.0)
                        } else {
                            0.5 + 0.5 * fast_sin(ph + spread_ph)
                        };
                        let ref_d = (pre_ms * 0.001 * sr).max(sr * 0.0035);
                        let sweep_span = if is_matrix { sr * 0.0055 } else { depth_s * (sr * 0.0045) };
                        let dl_delay = (if thru_zero {
                            ref_d + (lfo_l - 0.5) * 1.4 * sweep_span
                        } else {
                            12.0 + pre_ms * 0.001 * sr + lfo_l * sweep_span
                        })
                        .clamp(1.0, (MOD_BUF_LEN - 8) as f32);
                        let dr_delay = (if thru_zero {
                            ref_d + (lfo_r - 0.5) * 1.4 * sweep_span
                        } else {
                            12.0 + pre_ms * 0.001 * sr + lfo_r * sweep_span
                        })
                        .clamp(1.0, (MOD_BUF_LEN - 8) as f32);

                        let wet_l = read_cubic_hermite_pow2::<_, MOD_BUF_MASK>(buf_l, idx, dl_delay);
                        let wet_r = read_cubic_hermite_pow2::<_, MOD_BUF_MASK>(buf_r, idx, dr_delay);
                        let dry_l_ref = if thru_zero { read_cubic_hermite_pow2::<_, MOD_BUF_MASK>(buf_l, idx, ref_d) } else { in_l };
                        let dry_r_ref = if thru_zero { read_cubic_hermite_pow2::<_, MOD_BUF_MASK>(buf_r, idx, ref_d) } else { in_r };
                        let reg_eff = if is_matrix { (regen.abs().max(0.55)).copysign(regen) } else { regen };
                        buf_l[idx] = in_l + fast_tanh(wet_l * reg_eff * 1.1) * 0.92;
                        buf_r[idx] = in_r + fast_tanh(wet_r * reg_eff * 1.1) * 0.92;
                        lpf_l = flush_denorm(lpf_l + tone_a * (wet_l - lpf_l));
                        lpf_r = flush_denorm(lpf_r + tone_a * (wet_r - lpf_r));
                        let pol = if thru_zero && regen < 0.0 { -1.0 } else { 1.0 };
                        if route != 2 { *l = dry_l_ref * (1.0 - 0.4 * mix_s) + lpf_l * mix_s * pol; }
                        if route != 1 { *r = dry_r_ref * (1.0 - 0.4 * mix_s) + lpf_r * mix_s * pol; }
                    }
                    // 4: Analog Phaser (`opt=4/6/8 stages`, `opt2=0 Script R28-lifted / 1 Block R28 stage4->stage2 feedback`)
                    4 => {
                        ph = wrap01_inc(ph + rate_s * inv_sr);
                        let stages = match opt { 1 => 6usize, 2 => 8, _ => 4 };
                        let block_r28 = opt2 != 0;
                        let sweep_l = 0.5 + 0.5 * fast_sin(ph);
                        let sweep_r = 0.5 + 0.5 * fast_sin(ph + spread_ph);
                        let base_hz = if block_r28 { 220.0 } else { 170.0 };
                        let freq_l = base_hz * (1.0 + sweep_l * sweep_l * phaser_span_mult);
                        let freq_r = base_hz * (1.0 + sweep_r * sweep_r * phaser_span_mult);
                        let tl = (PI * freq_l * inv_sr).clamp(0.005, 0.75);
                        let tr = (PI * freq_r * inv_sr).clamp(0.005, 0.75);
                        let al = (1.0 - tl) / (1.0 + tl);
                        let ar = (1.0 - tr) / (1.0 + tr);
                        let fb_scale = if block_r28 { 0.92 } else { 0.42 };

                        if route != 2 {
                            let mut y = in_l + if !block_r28 { fast_tanh(fb_l * regen * fb_scale) } else { 0.0 };
                            for st in 0..stages {
                                if block_r28 && st == 1 {
                                    // 4-stage OTA phaser feedback: feeds stage-4 output back into stage-2 summing node
                                    y += fast_tanh(fb_l * (regen.abs().max(0.45) * 0.85 * regen.signum()));
                                }
                                let old = self.phaser_ap_l[bank][st];
                                let out = -al * y + old;
                                self.phaser_ap_l[bank][st] = flush_denorm(y + al * out);
                                y = out;
                            }
                            fb_l = y;
                            lpf_l = flush_denorm(lpf_l + tone_a * (y - lpf_l));
                            *l = in_l * (1.0 - 0.45 * mix_s) + lpf_l * (0.65 * mix_s);
                        }
                        if route != 1 {
                            let mut y = in_r + if !block_r28 { fast_tanh(fb_r * regen * fb_scale) } else { 0.0 };
                            for st in 0..stages {
                                if block_r28 && st == 1 {
                                    y += fast_tanh(fb_r * (regen.abs().max(0.45) * 0.85 * regen.signum()));
                                }
                                let old = self.phaser_ap_r[bank][st];
                                let out = -ar * y + old;
                                self.phaser_ap_r[bank][st] = flush_denorm(y + ar * out);
                                y = out;
                            }
                            fb_r = y;
                            lpf_r = flush_denorm(lpf_r + tone_a * (y - lpf_r));
                            *r = in_r * (1.0 - 0.45 * mix_s) + lpf_r * (0.65 * mix_s);
                        }
                    }
                    // 5: Brownface Harmonic Tremolo (800 Hz LPF/HPF crossover modulated 180 deg out of phase, `opt=Wave`)
                    5 => {
                        ph = wrap01_inc(ph + rate_s * inv_sr);
                        let w_l = trem_wave_01(ph, opt);
                        let w_r = trem_wave_01(wrap01_inc(ph + spread_ph), opt);
                        let d = (mix_s * depth_s).clamp(0.0, 1.0);
                        let gl_lo = 1.0 - d * w_l;
                        let gl_hi = 1.0 - d * (1.0 - w_l);
                        let gr_lo = 1.0 - d * w_r;
                        let gr_hi = 1.0 - d * (1.0 - w_r);
                        if route != 2 {
                            hp_l = flush_denorm(hp_l + xover_a * (in_l - hp_l));
                            let y = hp_l * gl_lo + (in_l - hp_l) * gl_hi;
                            lpf_l = flush_denorm(lpf_l + tone_a * (y - lpf_l));
                            *l = lpf_l;
                        }
                        if route != 1 {
                            hp_r = flush_denorm(hp_r + xover_a * (in_r - hp_r));
                            let y = hp_r * gr_lo + (in_r - hp_r) * gr_hi;
                            lpf_r = flush_denorm(lpf_r + tone_a * (y - lpf_r));
                            *r = lpf_r;
                        }
                    }
                    // 6: Studio Rotary Speaker (`opt=0 Slow`, `opt=1 Fast`, `opt=2 Brake`)
                    _ => {
                        let (tgt_horn, tgt_drum) = match opt {
                            1 => (rate_s.max(2.0), (rate_s * 0.78).max(1.5)),
                            2 => (0.0, 0.0), // Brake: smooth inertia spin-down to stop
                            _ => (0.85, 0.65),
                        };
                        horn_hz += 0.000085 * (tgt_horn - horn_hz);
                        drum_hz += 0.000040 * (tgt_drum - drum_hz);
                        ph = wrap01_inc(ph + horn_hz * inv_sr);
                        drum_ph = wrap01_inc(drum_ph + drum_hz * inv_sr);
                        let mono = match route {
                            1 => in_l,
                            2 => in_r,
                            _ => 0.5 * (in_l + in_r),
                        };
                        buf_l[idx] = mono;
                        hp_l = flush_denorm(hp_l + xover_a * (mono - hp_l));
                        let horn_tap_l = 32.0 + depth_s * 34.0 * (0.5 + 0.5 * fast_sin(ph));
                        let horn_tap_r = 32.0 + depth_s * 34.0 * (0.5 + 0.5 * fast_sin(ph + spread_ph));

                        buf_r[idx] = mono - hp_l;
                        let d_l = hp_l * (1.0 - 0.35 * depth_s * (0.5 + 0.5 * fast_sin(drum_ph)));
                        let d_r = hp_l * (1.0 - 0.35 * depth_s * (0.5 + 0.5 * fast_sin(drum_ph + spread_ph * 0.5)));
                        let h_l = read_cubic_hermite_pow2::<_, MOD_BUF_MASK>(buf_r, idx, horn_tap_l)
                            * (1.0 - 0.55 * depth_s * (0.5 - 0.5 * fast_sin(ph)));
                        let h_r = read_cubic_hermite_pow2::<_, MOD_BUF_MASK>(buf_r, idx, horn_tap_r)
                            * (1.0 - 0.55 * depth_s * (0.5 - 0.5 * fast_sin(ph + spread_ph)));
                        lpf_l = flush_denorm(lpf_l + tone_a * (d_l + h_l - lpf_l));
                        lpf_r = flush_denorm(lpf_r + tone_a * (d_r + h_r - lpf_r));
                        if route != 2 { *l = in_l * (1.0 - mix_s) + lpf_l * mix_s; }
                        if route != 1 { *r = in_r * (1.0 - mix_s) + lpf_r * mix_s; }
                    }
                }
                idx = (idx + 1) & MOD_BUF_MASK;
            }
        }

        self.mod_idx[bank] = idx;
        self.mod_phase[slot] = ph;
        self.mod_phase2[bank] = ph2;
        self.mod_lpf_l[bank] = lpf_l;
        self.mod_lpf_r[bank] = lpf_r;
        self.mod_hp_l[bank] = hp_l;
        self.mod_hp_r[bank] = hp_r;
        self.phaser_fb_l[bank] = fb_l;
        self.phaser_fb_r[bank] = fb_r;
        self.rotary_horn_hz[bank] = horn_hz;
        self.rotary_drum_hz[bank] = drum_hz;
        self.rotary_drum_phase[bank] = drum_ph;
        self.mod_mix_smooth[bank] = mix_s;
        self.mod_rate_smooth[bank] = rate_s;
        self.mod_depth_smooth[bank] = depth_s;
    }

    /// True-Mono Modulation (`Out Mode = Mono`): runs single-channel modulation and mirrors wet
    /// identically across L/R (`~45-50%` fewer cycles; Flash/SDRAM resident to keep ITCM lean).
    #[allow(clippy::too_many_arguments)]
    #[inline(never)]
    fn run_mono_mod(
        &mut self,
        slot: usize,
        model: usize,
        bank: usize,
        left: &mut [f32],
        right: &mut [f32],
        p: &[f32],
    ) {
        let sr = self.sample_rate.max(44_100) as f32;
        let mix_tgt = norm_0_100(p[0]);
        let rate_tgt = if p[1].is_finite() { p[1].clamp(0.05, 10.0) } else { 1.1 };
        let depth_tgt = norm_0_100(p[2]);
        let pre_ms = if p[3].is_finite() { p[3].clamp(0.0, 30.0) } else { 6.0 };
        let regen = if p[4].is_finite() { p[4].clamp(-95.0, 95.0) * 0.01 } else { 0.4 };
        let tone_hz = if p[5].is_finite() { p[5].clamp(800.0, 20000.0) } else { 9000.0 };
        let opt = if p[7].is_finite() { (p[7].clamp(0.0, 6.0) + 0.5) as usize } else { 0 };
        let opt2 = if p[8].is_finite() { (p[8].clamp(0.0, 2.0) + 0.5) as usize } else { 0 };

        if self.mod_mix_smooth[bank] < 0.0 {
            self.mod_mix_smooth[bank] = mix_tgt;
            self.mod_rate_smooth[bank] = rate_tgt;
            self.mod_depth_smooth[bank] = depth_tgt;
        }
        let inv_sr = 1.0 / sr;
        let tone_a = one_pole_hz_coeff(tone_hz, sr);
        let xover_a = one_pole_hz_coeff(800.0, sr);

        let hot = self.hot_lines.get_mut();
        let buf_l = &mut hot.mod_l[bank];
        let buf_r = &mut hot.mod_r[bank];
        let mut idx = self.mod_idx[bank];
        let mut ph = self.mod_phase[slot];
        let mut ph2 = self.mod_phase2[bank];
        let mut lpf_l = self.mod_lpf_l[bank];
        let mut hp_l = self.mod_hp_l[bank];
        let mut fb_l = self.phaser_fb_l[bank];
        let mut horn_hz = self.rotary_horn_hz[bank];
        let mut drum_hz = self.rotary_drum_hz[bank];
        let mut drum_ph = self.rotary_drum_phase[bank];
        let mut mix_s = self.mod_mix_smooth[bank];
        let mut rate_s = self.mod_rate_smooth[bank];
        let mut depth_s = self.mod_depth_smooth[bank];

        if model == 0 {
            let is_cls = opt == 1 || opt == 2;
            let is_spc = opt >= 3;
            let cls_vib = opt == 2;
            let eff_rate = match opt {
                3 => 0.25,
                4 => 0.42,
                5 => 0.62,
                6 => 0.88,
                _ => rate_tgt,
            };
            rate_s += 0.40 * (eff_rate - rate_s);
            let mod_inc = rate_s * inv_sr;
            let step_s = fast_sin(mod_inc);
            let step_c = fast_sin(wrap01_inc(mod_inc + 0.25));
            let mut lfo_s = fast_sin(ph);
            let mut lfo_c = fast_sin(wrap01_inc(ph + 0.25));
            let base = if is_spc {
                (5.0 + (opt - 3) as f32 * 1.6) * 0.001 * sr
            } else if is_cls {
                (pre_ms * 0.6 + 4.5) * 0.001 * sr
            } else {
                (pre_ms + 3.5) * 0.001 * sr
            };
            let eff_tone_a = if is_cls {
                one_pole_hz_coeff(tone_hz.min(4800.0), sr)
            } else {
                one_pole_hz_coeff(tone_hz.min(7500.0), sr)
            };
            let spc_span_base = (0.0022 + (opt - 3) as f32 * 0.0012) * sr;
            let vib_span = 0.0072 * sr;
            let tri_span = 0.0055 * sr;
            const S120: f32 = 0.866_025_4;

            let steady_md = (mix_tgt - mix_s).abs() < 1e-5 && (depth_tgt - depth_s).abs() < 1e-5;
            if steady_md {
                mix_s = mix_tgt;
                depth_s = depth_tgt;
            }
            let calc_md = |m_s: f32, d_s: f32| -> (f32, f32, f32) {
                let sp = if is_spc {
                    spc_span_base * (0.45 + 0.55 * d_s)
                } else if cls_vib {
                    d_s * vib_span
                } else {
                    d_s * tri_span
                };
                let a = m_s * 1.15;
                let a2 = a * a;
                let dg = if cls_vib {
                    1.0 - m_s
                } else {
                    1.0 - 0.5 * a2 + 0.041_666_7 * a2 * a2
                };
                (sp, dg, m_s)
            };
            let (s_span, s_dry_g, s_wet_g) = calc_md(mix_s, depth_s);

            for (l, r) in left.iter_mut().zip(right.iter_mut()) {
                let (span, dry_g, wet_g) = if steady_md {
                    (s_span, s_dry_g, s_wet_g)
                } else {
                    mix_s += 0.01 * (mix_tgt - mix_s);
                    depth_s += 0.01 * (depth_tgt - depth_s);
                    calc_md(mix_s, depth_s)
                };
                let in_l = *l;
                let in_r = *r;
                let in_m = 0.5 * (in_l + in_r);
                let drv = if is_cls { fast_tanh(in_m * 1.15) * 0.92 } else { in_m };
                buf_l[idx] = drv;
                buf_r[idx] = drv;

                let ns = lfo_s * step_c + lfo_c * step_s;
                let nc = lfo_c * step_c - lfo_s * step_s;
                lfo_s = ns;
                lfo_c = nc;

                let raw = if is_spc || is_cls {
                    read_cubic_hermite_pow2::<_, MOD_BUF_MASK>(buf_l, idx, base + span * (0.5 + 0.5 * lfo_s))
                } else {
                    let v0 = 0.5 + 0.5 * lfo_s;
                    let v1 = 0.5 + 0.5 * (-0.5 * lfo_s + S120 * lfo_c);
                    let v2 = 0.5 + 0.5 * (-0.5 * lfo_s - S120 * lfo_c);
                    let sum_l = read_linear_pow2::<_, MOD_BUF_MASK>(buf_l, idx, base + span * v0)
                        + read_linear_pow2::<_, MOD_BUF_MASK>(buf_l, idx, base + span * v1)
                        + read_linear_pow2::<_, MOD_BUF_MASK>(buf_l, idx, base + span * v2);
                    sum_l * (1.0 / 3.0)
                };
                lpf_l = flush_denorm(lpf_l + eff_tone_a * (raw - lpf_l));
                let wet_m = lpf_l * wet_g;
                *l = in_l * dry_g + wet_m;
                *r = in_r * dry_g + wet_m;
                idx = (idx + 1) & MOD_BUF_MASK;
            }
            ph = wrap01_any(ph + mod_inc * (left.len() as f32));
        } else {
            let mono_phaser_span_mult = if model == 4 { exp10_db(depth_s * 26.0) - 1.0 } else { 0.0 };
            for (l, r) in left.iter_mut().zip(right.iter_mut()) {
                mix_s += 0.01 * (mix_tgt - mix_s);
                rate_s += 0.008 * (rate_tgt - rate_s);
                depth_s += 0.01 * (depth_tgt - depth_s);

                let in_l = *l;
                let in_r = *r;
                let in_m = 0.5 * (in_l + in_r);

                match model {
                    1 => {
                        const GRAIN: f32 = 1536.0;
                        const INV_GRAIN: f32 = 1.0 / GRAIN;
                        let symph = opt != 0;
                        buf_l[idx] = in_m;
                        buf_r[idx] = in_m;
                        ph = wrap01_inc(ph + rate_s * inv_sr);
                        let cents_shift = (0.0015 + depth_s * if symph { 0.0185 } else { 0.0145 })
                            * (1.0 + if symph { 0.35 } else { 0.12 } * fast_sin(ph));
                        ph2 = wrap01_inc(ph2 + cents_shift.max(0.0005) * INV_GRAIN);
                        let pre_samp = pre_ms * 0.001 * sr + 24.0;
                        let u_a = ph2;
                        let u_b = wrap01_inc(ph2 + 0.5);
                        let w_a = 0.5 * (1.0 - fast_cos_rad(u_a * TAU));
                        let w_b = 1.0 - w_a;
                        let mut wl = read_cubic_hermite_pow2::<_, MOD_BUF_MASK>(buf_l, idx, pre_samp + u_a * GRAIN) * w_a
                            + read_cubic_hermite_pow2::<_, MOD_BUF_MASK>(buf_l, idx, pre_samp + u_b * GRAIN) * w_b;
                        if symph {
                            let c_tap = pre_samp + (sr * 0.0065) * (0.5 + 0.5 * fast_sin(ph + 0.33));
                            let sym_c = read_cubic_hermite_pow2::<_, MOD_BUF_MASK>(buf_l, idx, c_tap);
                            wl = wl * 0.68 + sym_c * 0.42;
                        }
                        lpf_l = flush_denorm(lpf_l + tone_a * (wl - lpf_l));
                        let wet_m = lpf_l * mix_s;
                        let dry_g = 1.0 - 0.35 * mix_s;
                        *l = in_l * dry_g + wet_m;
                        *r = in_r * dry_g + wet_m;
                    }
                    2 => {
                        ph = wrap01_inc(ph + rate_s * inv_sr);
                        let lfo_l = trem_wave_01(ph, opt);
                        let bulb_l = if opt2 == 0 { lfo_l * (0.65 + 0.35 * lfo_l) } else { lfo_l };
                        let d = (mix_s * depth_s).clamp(0.0, 1.0);
                        let yl = if opt2 != 0 {
                            let gl = 1.0 - d * bulb_l * 0.85;
                            let b_l = 0.14 * d * bulb_l;
                            (fast_tanh(in_m * gl * 1.15 + b_l) - fast_tanh(b_l)) * 0.92
                        } else {
                            in_m * (1.0 - d * bulb_l)
                        };
                        lpf_l = flush_denorm(lpf_l + tone_a * (yl - lpf_l));
                        *l = lpf_l;
                        *r = lpf_l;
                    }
                    3 => {
                        ph = wrap01_inc(ph + rate_s * inv_sr);
                        let is_matrix = opt == 2;
                        let thru_zero = opt == 1;
                        let lfo_l = if is_matrix { depth_s } else { 0.5 + 0.5 * fast_sin(ph) };
                        let ref_d = (pre_ms * 0.001 * sr).max(sr * 0.0035);
                        let sweep_span = if is_matrix { sr * 0.0055 } else { depth_s * (sr * 0.0045) };
                        let dl_delay = (if thru_zero {
                            ref_d + (lfo_l - 0.5) * 1.4 * sweep_span
                        } else {
                            12.0 + pre_ms * 0.001 * sr + lfo_l * sweep_span
                        })
                        .clamp(1.0, (MOD_BUF_LEN - 8) as f32);
                        let wet_l = read_cubic_hermite_pow2::<_, MOD_BUF_MASK>(buf_l, idx, dl_delay);
                        let dry_ref = if thru_zero { read_cubic_hermite_pow2::<_, MOD_BUF_MASK>(buf_l, idx, ref_d) } else { in_m };
                        let reg_eff = if is_matrix { (regen.abs().max(0.55)).copysign(regen) } else { regen };
                        let wr_val = in_m + fast_tanh(wet_l * reg_eff * 1.1) * 0.92;
                        buf_l[idx] = wr_val;
                        buf_r[idx] = wr_val;
                        lpf_l = flush_denorm(lpf_l + tone_a * (wet_l - lpf_l));
                        let pol = if thru_zero && regen < 0.0 { -1.0 } else { 1.0 };
                        let out_m = dry_ref * (1.0 - 0.4 * mix_s) + lpf_l * mix_s * pol;
                        *l = out_m;
                        *r = out_m;
                    }
                    4 => {
                        ph = wrap01_inc(ph + rate_s * inv_sr);
                        let stages = match opt { 1 => 6usize, 2 => 8, _ => 4 };
                        let block_r28 = opt2 != 0;
                        let sweep_l = 0.5 + 0.5 * fast_sin(ph);
                        let base_hz = if block_r28 { 220.0 } else { 170.0 };
                        let freq_l = base_hz * (1.0 + sweep_l * sweep_l * mono_phaser_span_mult);
                        let tl = (PI * freq_l * inv_sr).clamp(0.005, 0.75);
                        let al = (1.0 - tl) / (1.0 + tl);
                        let fb_scale = if block_r28 { 0.92 } else { 0.42 };
                        let mut y = in_m + if !block_r28 { fast_tanh(fb_l * regen * fb_scale) } else { 0.0 };
                        for st in 0..stages {
                            if block_r28 && st == 1 {
                                y += fast_tanh(fb_l * (regen.abs().max(0.45) * 0.85 * regen.signum()));
                            }
                            let old = self.phaser_ap_l[bank][st];
                            let out = -al * y + old;
                            self.phaser_ap_l[bank][st] = flush_denorm(y + al * out);
                            y = out;
                        }
                        fb_l = y;
                        lpf_l = flush_denorm(lpf_l + tone_a * (y - lpf_l));
                        let wet_m = lpf_l * (0.65 * mix_s);
                        let dry_g = 1.0 - 0.45 * mix_s;
                        *l = in_l * dry_g + wet_m;
                        *r = in_r * dry_g + wet_m;
                    }
                    5 => {
                        ph = wrap01_inc(ph + rate_s * inv_sr);
                        let w_l = trem_wave_01(ph, opt);
                        let d = (mix_s * depth_s).clamp(0.0, 1.0);
                        let gl_lo = 1.0 - d * w_l;
                        let gl_hi = 1.0 - d * (1.0 - w_l);
                        hp_l = flush_denorm(hp_l + xover_a * (in_m - hp_l));
                        let y = hp_l * gl_lo + (in_m - hp_l) * gl_hi;
                        lpf_l = flush_denorm(lpf_l + tone_a * (y - lpf_l));
                        *l = lpf_l;
                        *r = lpf_l;
                    }
                    _ => {
                        let (tgt_horn, tgt_drum) = match opt {
                            1 => (rate_s.max(2.0), (rate_s * 0.78).max(1.5)),
                            2 => (0.0, 0.0),
                            _ => (0.85, 0.65),
                        };
                        horn_hz += 0.000085 * (tgt_horn - horn_hz);
                        drum_hz += 0.000040 * (tgt_drum - drum_hz);
                        ph = wrap01_inc(ph + horn_hz * inv_sr);
                        drum_ph = wrap01_inc(drum_ph + drum_hz * inv_sr);
                        buf_l[idx] = in_m;
                        hp_l = flush_denorm(hp_l + xover_a * (in_m - hp_l));
                        let horn_tap_l = 32.0 + depth_s * 34.0 * (0.5 + 0.5 * fast_sin(ph));
                        buf_r[idx] = in_m - hp_l;
                        let d_l = hp_l * (1.0 - 0.35 * depth_s * (0.5 + 0.5 * fast_sin(drum_ph)));
                        let h_l = read_cubic_hermite_pow2::<_, MOD_BUF_MASK>(buf_r, idx, horn_tap_l)
                            * (1.0 - 0.55 * depth_s * (0.5 - 0.5 * fast_sin(ph)));
                        lpf_l = flush_denorm(lpf_l + tone_a * (d_l + h_l - lpf_l));
                        let wet_m = lpf_l * mix_s;
                        let dry_g = 1.0 - mix_s;
                        *l = in_l * dry_g + wet_m;
                        *r = in_r * dry_g + wet_m;
                    }
                }
                idx = (idx + 1) & MOD_BUF_MASK;
            }
        }

        self.mod_idx[bank] = idx;
        self.mod_phase[slot] = ph;
        self.mod_phase2[bank] = ph2;
        self.mod_lpf_l[bank] = lpf_l;
        self.mod_lpf_r[bank] = lpf_l;
        self.mod_hp_l[bank] = hp_l;
        self.mod_hp_r[bank] = hp_l;
        self.phaser_fb_l[bank] = fb_l;
        self.phaser_fb_r[bank] = fb_l;
        self.rotary_horn_hz[bank] = horn_hz;
        self.rotary_drum_hz[bank] = drum_hz;
        self.rotary_drum_phase[bank] = drum_ph;
        self.mod_mix_smooth[bank] = mix_s;
        self.mod_rate_smooth[bank] = rate_s;
        self.mod_depth_smooth[bank] = depth_s;
    }

    /// Coarse-to-fine WSOLA phase alignment helper for `run_pitch_bend_stereo`:
    /// Finds a candidate read delay in `[d_base .. d_base + search_len]` whose local 64-sample
    /// waveform closely matches the currently sounding grain at `d_ref`, eliminating splice comb-filtering.
    #[inline(never)]
    fn wsola_find_phase_match(
        buf: &[f32; MOD_BUF_LEN + RING_CACHE_STAGGER],
        write_idx: usize,
        d_ref: f32,
        d_base: f32,
        search_len: usize,
    ) -> f32 {
        let max_d = (MOD_BUF_LEN - 96) as f32;
        let d_ref_i = (d_ref + 0.5).clamp(48.0, max_d) as usize;
        let base_i = (d_base + 0.5).clamp(48.0, max_d - search_len as f32) as usize;

        let mut ref_taps = [0.0f32; 32];
        let mut ref_energy = 0.0f32;
        let ref_start = d_ref_i - 32;
        for (m, tap) in ref_taps.iter_mut().enumerate() {
            let pos = (write_idx + MOD_BUF_LEN - (ref_start + (m << 1))) & MOD_BUF_MASK;
            let v = buf[pos];
            *tap = v;
            ref_energy = fma_f32(v, v, ref_energy);
        }
        if ref_energy < 1e-8 {
            return (d_base + (search_len as f32) * 0.5).clamp(48.0, max_d);
        }

        // Coarse scan every 4 samples using 16 stride-4 taps (`m` even).
        let mut best_k = 0usize;
        let mut best_ssd = f32::MAX;
        let mut k = 0usize;
        while k <= search_len {
            let cand_start = base_i + k - 32;
            let mut ssd = 0.0f32;
            let mut m = 0usize;
            while m < 32 {
                let pos = (write_idx + MOD_BUF_LEN - (cand_start + (m << 1))) & MOD_BUF_MASK;
                let diff = ref_taps[m] - buf[pos];
                ssd = fma_f32(diff, diff, ssd);
                m += 2;
            }
            if ssd < best_ssd {
                best_ssd = ssd;
                best_k = k;
            }
            k += 4;
        }

        // Fine scan (+/-3 samples) using all 32 stride-2 taps, keeping neighbors for parabolic polish.
        let k_lo = best_k.saturating_sub(3);
        let k_hi = (best_k + 3).min(search_len);
        let mut fine_k = best_k;
        let mut fine_best = f32::MAX;
        let mut ssds = [0.0f32; 7];
        for (idx_s, kk) in (k_lo..=k_hi).enumerate() {
            let cand_start = base_i + kk - 32;
            let mut ssd = 0.0f32;
            for (m, &rt) in ref_taps.iter().enumerate() {
                let pos = (write_idx + MOD_BUF_LEN - (cand_start + (m << 1))) & MOD_BUF_MASK;
                let diff = rt - buf[pos];
                ssd = fma_f32(diff, diff, ssd);
            }
            ssds[idx_s] = ssd;
            if ssd < fine_best {
                fine_best = ssd;
                fine_k = kk;
            }
        }

        let mut frac = 0.0f32;
        if fine_k > k_lo && fine_k < k_hi {
            let rel = fine_k - k_lo;
            let s_prev = ssds[rel - 1];
            let s_curr = ssds[rel];
            let s_next = ssds[rel + 1];
            let denom = 2.0 * (s_prev - 2.0 * s_curr + s_next);
            if denom > 1e-12 {
                frac = ((s_prev - s_next) / denom).clamp(-0.5, 0.5);
            }
        }

        ((base_i + fine_k) as f32 + frac).clamp(48.0, max_d)
    }

    /// Polyphonic down-tuning pitch shifter (`Poly Drop`): autocorrelation-aligned dual-grain
    /// Dual-window Hann/WSOLA pitch FX for PRE slots `6=PITCH`, `7=SMHARM`, `8=EXPPCH`.
    /// All delay/grain/YIN buffers live strictly inside `FxLineMemory` (`.sdram_bss` on ARM).
    #[inline(never)]
    fn run_pitch_fx_stereo(
        &mut self,
        model: usize,
        left: &mut [f32],
        right: &mut [f32],
        p: &[f32],
        route: u8,
    ) {
        let sr = self.sample_rate.max(44_100) as f32;
        let n = left.len().min(right.len());
        if n == 0 {
            return;
        }
        let st = &mut self.fx_lines.get_mut().pitch_fx;
        if st.last_model != model as u8 {
            st.clear();
            st.last_model = model as u8;
        }

        let (ratio_tgt, mix_tgt, level_tgt, tone_norm, mono_wsola, exp_smooth) = match model {
            6 => {
                // PITCH: 0=Semi(-24..24), 1=Detune(-50..50ct), 2=Mix, 3=Tone, 4=Track(0=Mono,1=Poly), 5=Level
                let semi = if p[0].is_finite() { p[0].clamp(-24.0, 24.0) } else { 0.0 };
                let detune_ct = if p[1].is_finite() { p[1].clamp(-50.0, 50.0) } else { 0.0 };
                let mix = norm_0_100(p[2]);
                let tone = norm_0_100(p[3]);
                let poly = p[4].is_finite() && p[4] >= 0.5;
                let lvl = norm_0_100(p[5]) * 2.0;
                (exp2_f32((semi + detune_ct * 0.01) * (1.0 / 12.0)), mix, lvl, tone, !poly, false)
            }
            7 => {
                // SMHARM: 0=Key(0..11), 1=Scale(0..5), 2=Interval(0..9), 3=Mix, 4=Tone, 5=Level
                let key = if p[0].is_finite() { ((p[0] + 0.5) as usize).min(11) } else { 0 };
                let scale = if p[1].is_finite() { ((p[1] + 0.5) as usize).min(5) } else { 0 };
                let iv = if p[2].is_finite() { ((p[2] + 0.5) as usize).min(9) } else { 5 };
                let mix = norm_0_100(p[3]);
                let tone = norm_0_100(p[4]);
                let lvl = norm_0_100(p[5]) * 2.0;
                st.harm_shift_semis = diatonic_harmony_semitones(st.detected_midi, key, scale, iv);
                (exp2_f32(st.harm_shift_semis * (1.0 / 12.0)), mix, lvl, tone, true, false)
            }
            _ => {
                // EXPPCH: 0=Sweep(0..100%), 1=Heel(-24..24), 2=Toe(-24..24), 3=Preset(0..5), 4=Mix, 5=Level
                let sweep = norm_0_100(p[0]);
                let preset = if p[3].is_finite() { ((p[3] + 0.5) as usize).min(5) } else { 1 };
                let (heel, toe) = match preset {
                    1 => (0.0, 12.0),
                    2 => (0.0, 24.0),
                    3 => (0.0, -12.0),
                    4 => (0.0, -24.0),
                    5 => (0.0, 7.0),
                    _ => (
                        if p[1].is_finite() { p[1].clamp(-24.0, 24.0) } else { 0.0 },
                        if p[2].is_finite() { p[2].clamp(-24.0, 24.0) } else { 12.0 },
                    ),
                };
                let semi = heel + (toe - heel) * sweep;
                let mix = norm_0_100(p[4]);
                let lvl = norm_0_100(p[5]) * 2.0;
                (exp2_f32(semi * (1.0 / 12.0)), mix, lvl, 0.85, false, true)
            }
        };

        if st.mix_s < 0.0 {
            st.ratio_s = ratio_tgt;
            st.mix_s = mix_tgt;
            st.level_s = level_tgt;
        }
        let max_ratio = st.ratio_s.max(ratio_tgt);
        let [aa_b0, aa_b1, aa_b2, aa_a1, aa_a2] = if max_ratio > 1.04 {
            let fc = (0.34 * sr / max_ratio).clamp(2400.0, 18_500.0);
            biquad_butterworth_lpf(fc, sr)
        } else {
            [1.0, 0.0, 0.0, 0.0, 0.0]
        };
        let tone_hz = 1200.0 + tone_norm * tone_norm * 16_000.0;
        let tone_alpha = (1.0 - exp2_f32(-core::f32::consts::TAU * core::f32::consts::LOG2_E * tone_hz / sr)).clamp(0.05, 0.99);
        let win_len = if mono_wsola { 1024.0f32 } else { 1280.0f32 };
        let ratio_coef = if exp_smooth { 0.008f32 } else { 0.04f32 };
        let proc_l = route != 2;
        let proc_r = route != 1;

        let mut prev_ph = st.ph;
        for i in 0..n {
            let dry_l = if left[i].is_finite() { left[i] } else { 0.0 };
            let dry_r = if right[i].is_finite() { right[i] } else { 0.0 };

            // Decimated mono feed for Smart Harm autocorrelation pitch tracking.
            if model == 7 {
                let mono = 0.5 * (dry_l + dry_r);
                st.decim_acc += mono;
                st.decim_phase = st.decim_phase.wrapping_add(1);
                if st.decim_phase >= 4 {
                    st.decim_phase = 0;
                    st.decim[st.d_idx] = st.decim_acc * 0.25;
                    st.decim_acc = 0.0;
                    st.d_idx = (st.d_idx + 1) & PITCH_DECIM_MASK;
                }
                st.yin_counter = st.yin_counter.wrapping_add(1);
            }

            // Pre-shift anti-alias Butterworth LPF
            let al = aa_b0 * dry_l + aa_b1 * st.aa_l[0] + aa_b2 * st.aa_l[1]
                - aa_a1 * st.aa_l[2]
                - aa_a2 * st.aa_l[3];
            st.aa_l = [dry_l, st.aa_l[0], al, st.aa_l[2]];
            let ar = aa_b0 * dry_r + aa_b1 * st.aa_r[0] + aa_b2 * st.aa_r[1]
                - aa_a1 * st.aa_r[2]
                - aa_a2 * st.aa_r[3];
            st.aa_r = [dry_r, st.aa_r[0], ar, st.aa_r[2]];

            st.buf_l[st.w_idx] = if proc_l { al } else { dry_l };
            st.buf_r[st.w_idx] = if proc_r { ar } else { dry_r };

            st.ratio_s += ratio_coef * (ratio_tgt - st.ratio_s);
            st.mix_s += 0.02 * (mix_tgt - st.mix_s);
            st.level_s += 0.02 * (level_tgt - st.level_s);

            let delta = 1.0 - st.ratio_s;
            let ph_inc = (st.ratio_s - 1.0).abs() / win_len;
            st.d0 = (st.d0 + delta).clamp(48.0, (PITCH_FX_BUF_LEN - 64) as f32);
            st.d1 = (st.d1 + delta).clamp(48.0, (PITCH_FX_BUF_LEN - 64) as f32);
            st.ph += ph_inc.max(0.000_05);
            if st.ph >= 1.0 {
                st.ph -= 1.0;
            }
            let base_d = if st.ratio_s >= 1.0 { win_len + 160.0 } else { 128.0 };
            if st.ph < prev_ph {
                st.d0 = if mono_wsola {
                    pitch_wsola_snap_delay(&st.buf_l, st.w_idx, st.d1, base_d)
                } else {
                    base_d
                };
            }
            let ph1 = if st.ph >= 0.5 { st.ph - 0.5 } else { st.ph + 0.5 };
            let prev_ph1 = if prev_ph >= 0.5 { prev_ph - 0.5 } else { prev_ph + 0.5 };
            if ph1 < prev_ph1 {
                st.d1 = if mono_wsola {
                    pitch_wsola_snap_delay(&st.buf_l, st.w_idx, st.d0, base_d)
                } else {
                    base_d
                };
            }
            prev_ph = st.ph;

            let w0 = 0.5 * (1.0 - fast_cos_rad(st.ph * core::f32::consts::TAU));
            let w1 = 1.0 - w0;
            if proc_l {
                let wet_l = w0 * pitch_buf_read_frac(&st.buf_l, st.w_idx, st.d0)
                    + w1 * pitch_buf_read_frac(&st.buf_l, st.w_idx, st.d1);
                st.tone_l += tone_alpha * (wet_l - st.tone_l);
                left[i] = (dry_l * (1.0 - st.mix_s) + st.tone_l * st.mix_s) * st.level_s;
            }
            if proc_r {
                let wet_r = w0 * pitch_buf_read_frac(&st.buf_r, st.w_idx, st.d0)
                    + w1 * pitch_buf_read_frac(&st.buf_r, st.w_idx, st.d1);
                st.tone_r += tone_alpha * (wet_r - st.tone_r);
                right[i] = (dry_r * (1.0 - st.mix_s) + st.tone_r * st.mix_s) * st.level_s;
            }
            st.w_idx = (st.w_idx + 1) & PITCH_FX_MASK;
        }
        if model == 7 && st.yin_counter >= 128 {
            st.yin_counter = 0;
            pitch_fx_detect_midi(st, sr);
        }
    }

    /// Hann-windowed WSOLA overlap-add with transient detection.
    /// Params: `p[0]` Drop (`0..=11 => -1..-12 st`, `12 => Oct+Dry`), `p[1]` Mix (`0..=100%`),
    /// `p[2]` Tracking (`0=Fast 22ms, 1=Smooth 32ms`), `p[3]` Level (`0..=100%`, `50%` = unity).
    #[inline(never)]
    fn run_poly_drop_stereo(
        &mut self,
        left: &mut [f32],
        right: &mut [f32],
        p: &[f32],
        route: u8,
    ) {
        let drop_idx = if p[0].is_finite() {
            (p[0].clamp(0.0, 12.0) + 0.5) as usize
        } else {
            1
        };
        let oct_plus_dry = drop_idx >= 12;
        let semis = if oct_plus_dry {
            -12.0
        } else {
            -((drop_idx + 1) as f32)
        };
        let ratio = exp2_f32(semis * (1.0 / 12.0));
        let delta = 1.0 - ratio; // positive for downward pitch shift
        let mix_tgt = if p[1].is_finite() {
            (p[1] * 0.01).clamp(0.0, 1.0)
        } else {
            1.0
        };
        let smooth_chords = p[2].is_finite() && p[2] >= 0.5;
        let track_flag = u8::from(smooth_chords);
        let level_tgt = if p[3].is_finite() {
            (p[3] * 0.02).clamp(0.0, 2.0) // 50.0 => 1.0 exact unity
        } else {
            1.0
        };

        // Window length: Fast ~22 ms (1056), Smooth ~32 ms (1536) @ 48 kHz
        let win_len: f32 = if smooth_chords { 1536.0 } else { 1056.0 };
        let search_len: usize = if smooth_chords { 768 } else { 672 }; // down to ~62 Hz (Drop B/C)
        let base_d: f32 = 96.0;
        let ph_inc = (delta / win_len).max(1.0 / 4096.0);
        let max_d = (POLY_DROP_BUF_LEN - 96) as f32;

        let st = &mut self.poly_drop;
        if st.smooth_mix < 0.0 || st.last_tracking != track_flag || st.d0 < 48.0 || st.d1 < 48.0 {
            if st.smooth_mix < 0.0 || st.d0 < 48.0 || st.d1 < 48.0 {
                st.smooth_mix = mix_tgt;
                st.smooth_level = level_tgt;
            }
            st.phase = 0.0;
            st.d0 = base_d;
            st.d1 = base_d + 0.5 * win_len * delta;
            st.last_tracking = track_flag;
        }
        let mut w_idx = st.write_idx;
        let mut ph = st.phase;
        let mut d0 = st.d0;
        let mut d1 = st.d1;
        let mut fast_e = st.fast_env;
        let mut slow_e = st.slow_env;
        let mut mix_s = st.smooth_mix;
        let mut lvl_s = st.smooth_level;
        let mut dc_x = st.dc_x;
        let mut dc_y = st.dc_y;
        let buf = st.buf_mut();

        let n = left.len().min(right.len());
        for i in 0..n {
            let dry_l = if left[i].is_finite() { left[i] } else { 0.0 };
            let dry_r = if right[i].is_finite() { right[i] } else { 0.0 };
            let mono_in = match route {
                1 => dry_l,
                2 => dry_r,
                _ => 0.5 * (dry_l + dry_r),
            };
            buf[w_idx] = mono_in;

            let a = mono_in.abs();
            fast_e = fma_f32(a - fast_e, 0.025, fast_e);
            slow_e = fma_f32(a - slow_e, 0.0012, slow_e);
            let is_transient = fast_e > slow_e * 2.4 && fast_e > 0.015;

            mix_s = fma_f32(mix_tgt - mix_s, 0.015, mix_s);
            lvl_s = fma_f32(level_tgt - lvl_s, 0.015, lvl_s);

            let prev_ph = ph;
            ph += ph_inc;
            if ph >= 1.0 {
                ph -= 1.0;
                d0 = poly_drop_best_delay(buf, w_idx, d1, base_d, search_len);
            } else if prev_ph < 0.5 && ph >= 0.5 {
                d1 = poly_drop_best_delay(buf, w_idx, d0, base_d, search_len);
            } else if is_transient && d0 > base_d + (search_len as f32) * 0.75 && ph > 0.25 && ph < 0.75 {
                // On pick attack, align quiet grain early so attack stays tight & punchy.
                let w0_now = 0.5 - 0.5 * fast_cos_rad(ph * TAU);
                if w0_now < 0.2 {
                    d0 = poly_drop_best_delay(buf, w_idx, d1, base_d, search_len / 2);
                } else if w0_now > 0.8 {
                    d1 = poly_drop_best_delay(buf, w_idx, d0, base_d, search_len / 2);
                }
            }

            let w0 = 0.5 - 0.5 * fast_cos_rad(ph * TAU);
            let w1 = 1.0 - w0;
            let g0 = poly_drop_read_frac(buf, w_idx, d0);
            let g1 = poly_drop_read_frac(buf, w_idx, d1);
            let shifted_raw = fma_f32(g0, w0, g1 * w1);

            // Gentle ~10 Hz DC blocker
            let y_dc = fma_f32(dc_y, 0.9987, shifted_raw - dc_x);
            dc_x = shifted_raw;
            dc_y = if y_dc.is_finite() { y_dc } else { 0.0 };

            let shifted = dc_y;
            let wet = if oct_plus_dry {
                fma_f32(shifted, FRAC_1_SQRT_2, mono_in * FRAC_1_SQRT_2)
            } else {
                shifted
            };
            let out_m = fma_f32(wet - mono_in, mix_s, mono_in) * lvl_s;
            let out_safe = if out_m.is_finite() { out_m } else { 0.0 };
            match route {
                1 => {
                    left[i] = out_safe;
                    right[i] = dry_r;
                }
                2 => {
                    left[i] = dry_l;
                    right[i] = out_safe;
                }
                _ => {
                    let out_l = fma_f32(wet - dry_l, mix_s, dry_l) * lvl_s;
                    let out_r = fma_f32(wet - dry_r, mix_s, dry_r) * lvl_s;
                    left[i] = if out_l.is_finite() { out_l } else { 0.0 };
                    right[i] = if out_r.is_finite() { out_r } else { 0.0 };
                }
            }

            d0 = (d0 + delta).clamp(48.0, max_d);
            d1 = (d1 + delta).clamp(48.0, max_d);
            w_idx = (w_idx + 1) & POLY_DROP_BUF_MASK;
        }

        st.write_idx = w_idx;
        st.phase = ph;
        st.d0 = d0;
        st.d1 = d1;
        st.fast_env = flush_denorm(fast_e);
        st.slow_env = flush_denorm(slow_e);
        st.smooth_mix = mix_s;
        st.smooth_level = lvl_s;
        st.dc_x = dc_x;
        st.dc_y = dc_y;
    }

    /// Classic rock Expression Pitch Bend (`Red Bend`): pre-shift anti-aliased WSOLA
    /// (Waveform-Similarity Overlap-Add) phase-locked pitch shifter with 16 intervals
    /// (10 Pitch Bend, 4 Harmony, 2 Detune), Classic/Smooth feel, and Heel/Toe invert.
    #[inline(never)]
    fn run_pitch_bend_stereo(
        &mut self,
        bank: usize,
        left: &mut [f32],
        right: &mut [f32],
        p: &[f32],
        route: u8,
    ) {
        const WSOLA_SEARCH_LEN: usize = 672; // covers down to ~71.4 Hz (Drop D2 / Low E2) @ 48 kHz
        let sr = self.sample_rate.max(44_100) as f32;
        let mix_tgt = norm_0_100(p[0]);
        let raw_pedal = if p[1].is_finite() { (p[1] * 0.01).clamp(0.0, 1.0) } else { 1.0 };
        let mode = if p[2].is_finite() { (p[2].clamp(0.0, 15.0) + 0.5) as usize } else { 0 };
        let smooth_feel = p[3].is_finite() && p[3] >= 0.5;
        let invert_dir = p[4].is_finite() && p[4] >= 0.5;
        let pedal_tgt = if invert_dir { 1.0 - raw_pedal } else { raw_pedal };

        if self.wham_pedal_smooth[bank] < 0.0 {
            self.wham_pedal_smooth[bank] = pedal_tgt;
            self.wham_mix_smooth[bank] = mix_tgt;
        }
        let mut pedal_s = self.wham_pedal_smooth[bank];
        let mut mix_s = self.wham_mix_smooth[bank];
        let mut ph = self.wham_phase[bank];
        let mut d0 = self.wham_d0[bank];
        let mut d1 = self.wham_d1[bank];
        let mut idx = self.mod_idx[bank];
        let mut lpf_l = self.wham_lpf_l[bank];
        let mut lpf_r = self.wham_lpf_r[bank];
        let mut aa_l = self.wham_aa_l[bank];
        let mut aa_r = self.wham_aa_r[bank];
        let pedal_coef = if smooth_feel { 0.003 } else { 0.018 };
        let post_a = if smooth_feel { 0.85 } else { 0.92 };

        let wham_semis = |ps: f32| -> f32 {
            let glide = ((ps - 0.35) / 0.30).clamp(0.0, 1.0);
            match mode {
                0 => 24.0 * ps,
                1 => 12.0 * ps,
                2 => 7.0 * ps,
                3 => 5.0 * ps,
                4 => -2.0 * ps,
                5 => -5.0 * ps,
                6 => -7.0 * ps,
                7 => -12.0 * ps,
                8 => -24.0 * ps,
                9 => -36.0 * ps,
                10 => 3.0 + glide,
                11 => 5.0 + 2.0 * glide,
                12 => -7.0 + 2.0 * glide,
                13 => -12.0 + 24.0 * glide,
                14 => 0.10 * ps,
                _ => 0.25 * ps,
            }
        };

        // Pre-shift 2-pole Butterworth anti-aliasing LPF coefficients from worst-case upward shift this block.
        let ratio_now = exp2_f32(wham_semis(pedal_s) * (1.0 / 12.0));
        let ratio_tgt = exp2_f32(wham_semis(pedal_tgt) * (1.0 / 12.0));
        let aa_ratio = ratio_now.max(ratio_tgt);
        let [aa_b0, aa_b1, aa_b2, aa_a1, aa_a2] = if aa_ratio > 1.04 {
            let fc = (0.32 * sr / aa_ratio).clamp(2800.0, 18_500.0);
            biquad_butterworth_lpf(fc, sr)
        } else {
            [1.0, 0.0, 0.0, 0.0, 0.0]
        };

        let init_drift = if smooth_feel {
            1536.0
        } else if ratio_now < 0.95 {
            1440.0
        } else {
            1152.0
        };
        if d0 < 48.0 || d1 < 48.0 {
            ph = 0.0;
            if ratio_now >= 1.0 {
                d0 = init_drift + 160.0;
                d1 = 0.5 * init_drift + 160.0;
            } else {
                d0 = 96.0;
                d1 = 96.0 + 0.5 * init_drift;
            }
        }

        let steady_pedal = (pedal_tgt - pedal_s).abs() < 1e-5;
        let steady_mix = (mix_tgt - mix_s).abs() < 1e-5;
        if steady_pedal {
            pedal_s = pedal_tgt;
        }
        if steady_mix {
            mix_s = mix_tgt;
        }
        let steady_semis = wham_semis(pedal_s);
        let steady_ratio = exp2_f32(steady_semis * (1.0 / 12.0));
        let steady_max_drift = if smooth_feel {
            1536.0
        } else if steady_ratio < 0.95 {
            1440.0
        } else {
            1152.0
        };
        let steady_ph_inc = (steady_ratio - 1.0).abs() / steady_max_drift;
        let steady_delta = 1.0 - steady_ratio;
        let steady_d_base = if steady_ratio >= 1.0 { steady_max_drift + 160.0 } else { 96.0 };
        let steady_up_base = steady_max_drift + 160.0;
        let steady_wet_engage = ((steady_semis.abs() - 0.005) / 0.045).clamp(0.0, 1.0);

        let wham_stereo = p[crate::MOD_STEREO_PARAM_IDX].is_finite()
            && p[crate::MOD_STEREO_PARAM_IDX] >= 0.5;
        let mono_sum = !wham_stereo && route == 0;
        let mono_in = mono_sum
            || (route == 0
                && left.len() == right.len()
                && left.iter().zip(right.iter()).all(|(a, b)| a.to_bits() == b.to_bits()));

        let max_delay = (MOD_BUF_LEN - 96) as f32;
        let hot = self.hot_lines.get_mut();
        let buf_l = &mut hot.mod_l[bank];
        let buf_r = &mut hot.mod_r[bank];

        if steady_pedal && steady_wet_engage <= 0.0 {
            for (l, r) in left.iter_mut().zip(right.iter_mut()) {
                if !steady_mix {
                    mix_s += 0.01 * (mix_tgt - mix_s);
                }
                let in_l = if route != 2 && l.is_finite() { *l } else { 0.0 };
                let in_r = if route != 1 && r.is_finite() { *r } else { 0.0 };
                let in_m = if mono_sum { 0.5 * (in_l + in_r) } else { in_l };
                buf_l[idx] = in_m;
                buf_r[idx] = if mono_in { in_m } else { in_r };
                idx = (idx + 1) & MOD_BUF_MASK;
                if mono_in {
                    lpf_l = flush_denorm(lpf_l + post_a * (in_m - lpf_l));
                    *l = in_l * (1.0 - mix_s) + lpf_l * mix_s;
                    *r = in_r * (1.0 - mix_s) + lpf_l * mix_s;
                } else {
                    if route != 2 {
                        lpf_l = flush_denorm(lpf_l + post_a * (in_l - lpf_l));
                        *l = in_l * (1.0 - mix_s) + lpf_l * mix_s;
                    }
                    if route != 1 {
                        lpf_r = flush_denorm(lpf_r + post_a * (in_r - lpf_r));
                        *r = in_r * (1.0 - mix_s) + lpf_r * mix_s;
                    }
                }
            }
            if mono_in {
                lpf_r = lpf_l;
            }
        } else {
            for (l, r) in left.iter_mut().zip(right.iter_mut()) {
                let (delta, ph_inc, d_base, up_base, wet_engage) = if steady_pedal {
                    (steady_delta, steady_ph_inc, steady_d_base, steady_up_base, steady_wet_engage)
                } else {
                    pedal_s += pedal_coef * (pedal_tgt - pedal_s);
                    let semis = wham_semis(pedal_s);
                    let ratio = exp2_f32(semis * (1.0 / 12.0));
                    let max_drift = if smooth_feel {
                        1536.0
                    } else if ratio < 0.95 {
                        1440.0
                    } else {
                        1152.0
                    };
                    let up_b = max_drift + 160.0;
                    (
                        1.0 - ratio,
                        (ratio - 1.0).abs() / max_drift,
                        if ratio >= 1.0 { up_b } else { 96.0 },
                        up_b,
                        ((semis.abs() - 0.005) / 0.045).clamp(0.0, 1.0),
                    )
                };
                if !steady_mix {
                    mix_s += 0.01 * (mix_tgt - mix_s);
                }

                let in_l = if route != 2 && l.is_finite() { *l } else { 0.0 };
                let in_r = if route != 1 && r.is_finite() { *r } else { 0.0 };
                let in_m = if mono_sum { 0.5 * (in_l + in_r) } else { in_l };
                let aa_out_l = if route != 2 {
                    aa_l.process(in_m, aa_b0, aa_b1, aa_b2, aa_a1, aa_a2)
                } else {
                    0.0
                };
                let aa_out_r = if mono_in {
                    aa_out_l
                } else if route != 1 {
                    aa_r.process(in_r, aa_b0, aa_b1, aa_b2, aa_a1, aa_a2)
                } else {
                    0.0
                };
                buf_l[idx] = aa_out_l;
                buf_r[idx] = aa_out_r;

                d0 += delta;
                d1 += delta;

                let prev_ph = ph;
                ph += ph_inc;
                let wrapped = ph >= 1.0;
                if wrapped {
                    ph = wrap01_any(ph);
                }

                let ref_buf: &[f32; MOD_BUF_LEN + RING_CACHE_STAGGER] =
                    if route == 2 { &*buf_r } else { &*buf_l };

                if wrapped {
                    d0 = Self::wsola_find_phase_match(ref_buf, idx, d1, d_base, WSOLA_SEARCH_LEN);
                }
                if prev_ph < 0.5 && (ph >= 0.5 || wrapped) {
                    d1 = Self::wsola_find_phase_match(ref_buf, idx, d0, d_base, WSOLA_SEARCH_LEN);
                }

                if d0 < 48.0 {
                    d0 = Self::wsola_find_phase_match(ref_buf, idx, d0, up_base, WSOLA_SEARCH_LEN);
                } else if d0 > max_delay {
                    d0 = Self::wsola_find_phase_match(ref_buf, idx, d0, 96.0, WSOLA_SEARCH_LEN);
                }
                if d1 < 48.0 {
                    d1 = Self::wsola_find_phase_match(ref_buf, idx, d1, up_base, WSOLA_SEARCH_LEN);
                } else if d1 > max_delay {
                    d1 = Self::wsola_find_phase_match(ref_buf, idx, d1, 96.0, WSOLA_SEARCH_LEN);
                }

                let w0 = 0.5 - 0.5 * fast_sin(wrap01_inc(ph + 0.25));
                let w1 = 1.0 - w0;

                if mono_in {
                    let raw_wet = if wet_engage <= 0.0 {
                        in_m
                    } else {
                        let shifted = w0 * read_cubic_hermite_pow2::<_, MOD_BUF_MASK>(buf_l, idx, d0)
                            + w1 * read_cubic_hermite_pow2::<_, MOD_BUF_MASK>(buf_l, idx, d1);
                        in_m + wet_engage * (shifted - in_m)
                    };
                    lpf_l = flush_denorm(lpf_l + post_a * (raw_wet - lpf_l));
                    *l = in_l * (1.0 - mix_s) + lpf_l * mix_s;
                    *r = in_r * (1.0 - mix_s) + lpf_l * mix_s;
                } else {
                    if route != 2 {
                        let raw_wet = if wet_engage <= 0.0 {
                            in_l
                        } else {
                            let shifted = w0 * read_cubic_hermite_pow2::<_, MOD_BUF_MASK>(buf_l, idx, d0)
                                + w1 * read_cubic_hermite_pow2::<_, MOD_BUF_MASK>(buf_l, idx, d1);
                            in_l + wet_engage * (shifted - in_l)
                        };
                        lpf_l = flush_denorm(lpf_l + post_a * (raw_wet - lpf_l));
                        *l = in_l * (1.0 - mix_s) + lpf_l * mix_s;
                    }
                    if route != 1 {
                        let raw_wet = if wet_engage <= 0.0 {
                            in_r
                        } else {
                            let shifted = w0 * read_cubic_hermite_pow2::<_, MOD_BUF_MASK>(buf_r, idx, d0)
                                + w1 * read_cubic_hermite_pow2::<_, MOD_BUF_MASK>(buf_r, idx, d1);
                            in_r + wet_engage * (shifted - in_r)
                        };
                        lpf_r = flush_denorm(lpf_r + post_a * (raw_wet - lpf_r));
                        *r = in_r * (1.0 - mix_s) + lpf_r * mix_s;
                    }
                }
                idx = (idx + 1) & MOD_BUF_MASK;
            }
            if mono_in {
                aa_r = aa_l;
                lpf_r = lpf_l;
            }
        }

        self.mod_idx[bank] = idx;
        self.wham_phase[bank] = ph;
        self.wham_d0[bank] = d0;
        self.wham_d1[bank] = d1;
        self.wham_pedal_smooth[bank] = pedal_s;
        self.wham_mix_smooth[bank] = mix_s;
        self.wham_lpf_l[bank] = lpf_l;
        self.wham_lpf_r[bank] = lpf_r;
        self.wham_aa_l[bank] = aa_l;
        self.wham_aa_r[bank] = aa_r;
    }

    /// Pro 1–2000 ms Cubic-Hermite Stereo Delay (`0=Digital`, `1=BBD`, `2=Dual/PingPong`, `3=Tape Echo`)
    /// with Tempo Sync, click-free crossfade/tape-glide time changes, feedback HPF/LPF, Drive & Trails.
    #[allow(clippy::too_many_arguments)]
    #[cfg_attr(target_os = "none", unsafe(link_section = ".text.itcm_dsp"))]
    fn run_stereo_delay(
        &mut self,
        _slot: usize,
        model: usize,
        bank: usize,
        left: &mut [f32],
        right: &mut [f32],
        p: &[f32],
        route: u8,
        trails_mute_in: bool,
    ) {
        let bank = bank.min(FX_BANKS - 1);
        let is_stereo_dly = model == crate::DlyModel::StereoDelay as usize;
        let mix_tgt = norm_0_100(p[0]);
        let fb_tgt = if is_stereo_dly {
            (norm_0_100(p[1]) * 0.95).clamp(0.0, 0.95)
        } else {
            (norm_0_100(p[1]) * 0.96).clamp(0.0, 0.96)
        };
        let sr = self.sample_rate.max(44_100) as f32;
        let sync_div = if p[3].is_finite() { (p[3].clamp(0.0, 6.0) + 0.5) as usize } else { 0 };
        let time_ms = sync_div_ms(sync_div, self.tempo_bpm).unwrap_or_else(|| {
            if is_stereo_dly {
                if p[2].is_finite() { p[2].clamp(20.0, 1500.0) } else { 360.0 }
            } else if p[2].is_finite() {
                p[2].clamp(1.0, 2000.0)
            } else {
                350.0
            }
        });
        let time_r_ms = if is_stereo_dly {
            if p[4].is_finite() { p[4].clamp(20.0, 1500.0) } else { 480.0 }
        } else {
            time_ms
        };
        let locut_hz = if is_stereo_dly {
            80.0
        } else if p[4].is_finite() {
            p[4].clamp(20.0, 1000.0)
        } else {
            100.0
        };
        let hicut_hz = if is_stereo_dly {
            if p[5].is_finite() { p[5].clamp(1000.0, 16000.0) } else { 6500.0 }
        } else if p[5].is_finite() {
            p[5].clamp(800.0, 20000.0)
        } else {
            6500.0
        };
        let mod_rate = if is_stereo_dly {
            if p[6].is_finite() { p[6].clamp(0.1, 5.0) } else { 0.8 }
        } else if p[6].is_finite() {
            p[6].clamp(0.1, 6.0)
        } else {
            1.2
        };
        let mod_depth = norm_0_100(p[7]);
        let drive = if is_stereo_dly { 0.0 } else { norm_0_100(p[8]) };
        let spread = if is_stereo_dly {
            1.0
        } else {
            norm_0_100(p[9])
        };
        let cross_fb_amt = if is_stereo_dly {
            if p[8].is_finite() { p[8].clamp(0.0, 80.0) * 0.01 } else { 0.20 }
        } else {
            0.0
        };
        let opt11 = if is_stereo_dly {
            0
        } else if p[11].is_finite() {
            (p[11].clamp(0.0, 5.0) + 0.5) as usize
        } else {
            0
        };
        let ep3_pre = model == 3 && p[12].is_finite() && p[12] >= 0.5;
        let duck_on = model == 0 && opt11 != 0;
        let bbd_mod_scale = if model == 1 {
            match opt11 {
                1 => 2.35f32, // Vibrato deep pitch warble
                2 => 0.0,     // Off
                _ => 1.0,     // Chorus
            }
        } else {
            1.0
        };
        let dual_r_ratio = if model == 2 {
            match opt11 {
                1 => 1.0f32,     // 1:1
                2 => 0.6667,     // 2:3 Triplet
                3 => 0.618,      // Golden ratio
                _ => 0.75,       // 3:4 Dotted
            }
        } else {
            1.0
        };

        let max_tap = (DELAY_BUF_LEN - 16) as f32;
        let tap_target = (time_ms * 0.001 * sr).clamp(4.0, max_tap);
        let tap_r_target = (time_r_ms * 0.001 * sr).clamp(4.0, max_tap);

        let is_glide = model == 1 || model == 3;
        if self.delay_tap_smooth[bank] < 1.0 {
            self.delay_tap_smooth[bank] = tap_target;
            self.delay_tap_target[bank] = tap_target;
            self.delay_tap_alt[bank] = tap_target;
            self.delay_xfade[bank] = 1.0;
            self.delay_tap_r_smooth[bank] = tap_r_target;
            self.delay_tap_r_target[bank] = tap_r_target;
            self.delay_tap_r_alt[bank] = tap_r_target;
            self.delay_xfade_r[bank] = 1.0;
            self.delay_mix_smooth[bank] = mix_tgt;
            self.delay_fb_smooth[bank] = fb_tgt;
        } else {
            if !is_glide {
                if (tap_target - self.delay_tap_target[bank]).abs() > 12.0 {
                    self.delay_tap_alt[bank] = self.delay_tap_smooth[bank];
                    self.delay_tap_target[bank] = tap_target;
                    self.delay_tap_smooth[bank] = tap_target;
                    self.delay_xfade[bank] = 0.0;
                } else {
                    self.delay_tap_target[bank] = tap_target;
                }
            }
            if is_stereo_dly {
                if self.delay_tap_r_smooth[bank] < 1.0 {
                    self.delay_tap_r_smooth[bank] = tap_r_target;
                    self.delay_tap_r_target[bank] = tap_r_target;
                    self.delay_tap_r_alt[bank] = tap_r_target;
                    self.delay_xfade_r[bank] = 1.0;
                } else if (tap_r_target - self.delay_tap_r_target[bank]).abs() > 12.0 {
                    self.delay_tap_r_alt[bank] = self.delay_tap_r_smooth[bank];
                    self.delay_tap_r_target[bank] = tap_r_target;
                    self.delay_tap_r_smooth[bank] = tap_r_target;
                    self.delay_xfade_r[bank] = 0.0;
                } else {
                    self.delay_tap_r_target[bank] = tap_r_target;
                }
            }
        }

        let hp_a = one_pole_hz_coeff(locut_hz, sr);
        let lp_a = one_pole_hz_coeff(if model == 1 { hicut_hz.min(3800.0) } else { hicut_hz }, sr);
        let ep3_hp_a = one_pole_hz_coeff(320.0, sr);
        let tape_sat = 1.0 + drive * 1.85;
        let mod_inc = mod_rate / sr;
        let flutter_inc = 7.3 / sr;
        let dual_mode = model == 2;
        let ping_amt = if is_stereo_dly {
            cross_fb_amt
        } else if dual_mode {
            0.45 * spread
        } else {
            0.35 * spread
        };
        let r_ratio = if dual_mode {
            1.0 - (1.0 - dual_r_ratio) * spread.max(0.25)
        } else {
            1.0
        };
        let half_widen = if is_stereo_dly || dual_mode || spread <= 0.05 {
            0.0
        } else {
            spread * sr * 0.0020
        };
        let self_g = 1.0 - ping_amt;
        let mod_scale = mod_depth * bbd_mod_scale * (sr * 0.0022);
        let flut_scale = mod_depth * (sr * 0.00055);
        let ep3_bias_tanh = fast_tanh(0.04);
        let tape_bias = 0.09 * drive;
        let tape_bias_tanh = fast_tanh(tape_bias);
        let bbd_sat = 1.0 + 0.35 * drive;
        let dig_sat = 1.0 + 0.28 * drive;
        let step_s = fast_sin(mod_inc);
        let step_c = fast_sin(wrap01_inc(mod_inc + 0.25));
        let fl_step_s = fast_sin(flutter_inc);
        let fl_step_c = fast_sin(wrap01_inc(flutter_inc + 0.25));

        let lines = self.fx_lines.get_mut();
        let buf_l = &mut lines.delay_l[bank];
        let buf_r = &mut lines.delay_r[bank];
        let mut idx = self.delay_idx[bank];
        let mut tap_s = self.delay_tap_smooth[bank];
        let tap_alt = self.delay_tap_alt[bank];
        let mut xfade = self.delay_xfade[bank];
        let mut tap_r_s = self.delay_tap_r_smooth[bank];
        let tap_r_alt = self.delay_tap_r_alt[bank];
        let mut xfade_r = self.delay_xfade_r[bank];
        let mut lfo_ph = self.delay_lfo_phase[bank];
        let mut fl_ph = self.delay_flutter_phase[bank];
        let mut lfo_s = fast_sin(lfo_ph);
        let mut lfo_c = fast_sin(wrap01_inc(lfo_ph + 0.25));
        let mut fl_s = fast_sin(fl_ph);
        let mut fl_c = fast_sin(wrap01_inc(fl_ph + 0.25));
        let mut hpf_l = self.delay_hpf_l[bank];
        let mut hpf_r = self.delay_hpf_r[bank];
        let mut lpf_l = self.delay_lpf_l[bank];
        let mut lpf_r = self.delay_lpf_r[bank];
        let mut mix_s = self.delay_mix_smooth[bank];
        let mut fb_s = self.delay_fb_smooth[bank];
        let mut duck_env = self.dly_duck_env[bank];
        let mut ep3_l = self.dly_ep3_hp_l[bank];
        let mut ep3_r = self.dly_ep3_hp_r[bank];
        let mut blk_pk = 0.0f32;

        if is_stereo_dly
            && !trails_mute_in
            && route == 0
            && xfade >= 1.0
            && xfade_r >= 1.0
            && (tap_target - tap_s).abs() <= 0.05
            && (tap_r_target - tap_r_s).abs() <= 0.05
            && tap_s - mod_scale >= 72.0
            && tap_r_s - mod_scale >= 72.0
        {
            let total = left.len().min(right.len());
            let steady_mix_fb = (mix_tgt - mix_s).abs() < 1e-5 && (fb_tgt - fb_s).abs() < 1e-5;
            if steady_mix_fb {
                mix_s = mix_tgt;
                fb_s = fb_tgt;
            }
            let mod_on = mod_scale > 0.0001;
            let mut dl_blk = [0.0f32; 64];
            let mut dr_blk = [0.0f32; 64];
            let mut lfo_l_blk = [0.0f32; 64];
            let mut lfo_r_blk = [0.0f32; 64];
            let mut offset = 0usize;

            while offset < total {
                let chunk_len = (total - offset).min(64);
                if mod_on {
                    for i in 0..chunk_len {
                        let ns = lfo_s * step_c + lfo_c * step_s;
                        let nc = lfo_c * step_c - lfo_s * step_s;
                        lfo_s = ns;
                        lfo_c = nc;
                        lfo_l_blk[i] = ns * mod_scale;
                        lfo_r_blk[i] = nc * mod_scale;
                    }
                    for i in 0..chunk_len {
                        let w = (idx + i) & DELAY_BUF_MASK;
                        dl_blk[i] = read_cubic_hermite_pow2::<_, DELAY_BUF_MASK>(buf_l, w, (tap_s + lfo_l_blk[i]).clamp(1.0, max_tap));
                    }
                    for i in 0..chunk_len {
                        let w = (idx + i) & DELAY_BUF_MASK;
                        dr_blk[i] = read_cubic_hermite_pow2::<_, DELAY_BUF_MASK>(buf_r, w, (tap_r_s + lfo_r_blk[i]).clamp(1.0, max_tap));
                    }
                } else {
                    let t_l = tap_s.clamp(1.0, max_tap);
                    let t_r = tap_r_s.clamp(1.0, max_tap);
                    for i in 0..chunk_len {
                        let w = (idx + i) & DELAY_BUF_MASK;
                        dl_blk[i] = read_cubic_hermite_pow2::<_, DELAY_BUF_MASK>(buf_l, w, t_l);
                    }
                    for i in 0..chunk_len {
                        let w = (idx + i) & DELAY_BUF_MASK;
                        dr_blk[i] = read_cubic_hermite_pow2::<_, DELAY_BUF_MASK>(buf_r, w, t_r);
                    }
                }

                for (i, (l, r)) in left[offset..offset + chunk_len]
                    .iter_mut()
                    .zip(right[offset..offset + chunk_len].iter_mut())
                    .enumerate()
                {
                    if !steady_mix_fb {
                        mix_s += 0.015 * (mix_tgt - mix_s);
                        fb_s += 0.015 * (fb_tgt - fb_s);
                    }
                    let dl = dl_blk[i];
                    let dr = dr_blk[i];
                    let in_l = *l;
                    let in_r = *r;
                    blk_pk = blk_pk.max(dl.abs().max(dr.abs()).max(in_l.abs().max(in_r.abs())));
                    hpf_l = flush_denorm(hpf_l + hp_a * (dl - hpf_l));
                    hpf_r = flush_denorm(hpf_r + hp_a * (dr - hpf_r));
                    let hp_l = dl - hpf_l;
                    let hp_r = dr - hpf_r;
                    lpf_l = flush_denorm(lpf_l + lp_a * (hp_l - lpf_l));
                    lpf_r = flush_denorm(lpf_r + lp_a * (hp_r - lpf_r));
                    let fb_sig_l = soft_limit(lpf_l);
                    let fb_sig_r = soft_limit(lpf_r);
                    dl_blk[i] = (in_l + fb_s * (fb_sig_l * self_g + fb_sig_r * ping_amt)).clamp(-3.5, 3.5);
                    dr_blk[i] = (in_r + fb_s * (fb_sig_r * self_g + fb_sig_l * ping_amt)).clamp(-3.5, 3.5);
                    *l = in_l + (lpf_l * 0.65 + dl * 0.35) * mix_s;
                    *r = in_r + (lpf_r * 0.65 + dr * 0.35) * mix_s;
                }

                let first = (DELAY_BUF_LEN - idx).min(chunk_len);
                for i in 0..first {
                    buf_l[idx + i] = dl_blk[i];
                }
                for i in first..chunk_len {
                    buf_l[i - first] = dl_blk[i];
                }
                for i in 0..first {
                    buf_r[idx + i] = dr_blk[i];
                }
                for i in first..chunk_len {
                    buf_r[i - first] = dr_blk[i];
                }
                idx = (idx + chunk_len) & DELAY_BUF_MASK;
                offset += chunk_len;
            }
        } else {
            for (l, r) in left.iter_mut().zip(right.iter_mut()) {
                mix_s += 0.015 * (mix_tgt - mix_s);
                fb_s += 0.015 * (fb_tgt - fb_s);
            if is_glide {
                tap_s += 0.0012 * (tap_target - tap_s);
            } else {
                if xfade < 1.0 {
                    xfade = (xfade + 0.0011).min(1.0);
                } else if (tap_target - tap_s).abs() > 0.05 {
                    tap_s += 0.002 * (tap_target - tap_s);
                }
                if is_stereo_dly {
                    if xfade_r < 1.0 {
                        xfade_r = (xfade_r + 0.0011).min(1.0);
                    } else if (tap_r_target - tap_r_s).abs() > 0.05 {
                        tap_r_s += 0.002 * (tap_r_target - tap_r_s);
                    }
                }
            }

            // Optional Tape Echo JFET preamp coloring on dry & send path
            if ep3_pre && !trails_mute_in {
                if route != 2 {
                    ep3_l = flush_denorm(ep3_l + ep3_hp_a * (*l - ep3_l));
                    let x = *l + (*l - ep3_l) * 0.14;
                    *l = (fast_tanh(x * 1.18 + 0.04) - ep3_bias_tanh) * 0.92;
                }
                if route != 1 {
                    ep3_r = flush_denorm(ep3_r + ep3_hp_a * (*r - ep3_r));
                    let x = *r + (*r - ep3_r) * 0.14;
                    *r = (fast_tanh(x * 1.18 + 0.04) - ep3_bias_tanh) * 0.92;
                }
            }

            let ns = lfo_s * step_c + lfo_c * step_s;
            let nc = lfo_c * step_c - lfo_s * step_s;
            lfo_s = ns;
            lfo_c = nc;
            let mut lfo = lfo_s * mod_scale;
            let lfo_r_quad = lfo_c * mod_scale;
            if model == 3 {
                let fns = fl_s * fl_step_c + fl_c * fl_step_s;
                let fnc = fl_c * fl_step_c - fl_s * fl_step_s;
                fl_s = fns;
                fl_c = fnc;
                lfo += fl_s * flut_scale;
            }
            let (mut dl, mut dr) = if is_stereo_dly {
                let tap_l = (tap_s + lfo).clamp(1.0, max_tap);
                let tap_r = (tap_r_s + lfo_r_quad).clamp(1.0, max_tap);
                let nl = if xfade < 1.0 {
                    let alt_l = (tap_alt + lfo).clamp(1.0, max_tap);
                    let cur_l = read_cubic_hermite_pow2::<_, DELAY_BUF_MASK>(buf_l, idx, tap_l);
                    let old_l = read_cubic_hermite_pow2::<_, DELAY_BUF_MASK>(buf_l, idx, alt_l);
                    old_l * (1.0 - xfade) + cur_l * xfade
                } else {
                    read_cubic_hermite_pow2::<_, DELAY_BUF_MASK>(buf_l, idx, tap_l)
                };
                let nr = if xfade_r < 1.0 {
                    let alt_r = (tap_r_alt + lfo_r_quad).clamp(1.0, max_tap);
                    let cur_r = read_cubic_hermite_pow2::<_, DELAY_BUF_MASK>(buf_r, idx, tap_r);
                    let old_r = read_cubic_hermite_pow2::<_, DELAY_BUF_MASK>(buf_r, idx, alt_r);
                    old_r * (1.0 - xfade_r) + cur_r * xfade_r
                } else {
                    read_cubic_hermite_pow2::<_, DELAY_BUF_MASK>(buf_r, idx, tap_r)
                };
                (nl, nr)
            } else if model == 3 && opt11 > 0 {
                // Multi-head Tape Echo playback (Head 1=1.0, Head 2=0.67, Head 3=0.37)
                let read_hd = |buf: &[f32; DELAY_BUF_LEN + RING_CACHE_STAGGER], scale: f32, off: f32| {
                    let t = (tap_s * scale + off).clamp(1.0, max_tap);
                    read_cubic_hermite_pow2::<_, DELAY_BUF_MASK>(buf, idx, t)
                };
                match opt11 {
                    1 => (read_hd(buf_l, 0.67, -half_widen + lfo), read_hd(buf_r, 0.67, half_widen - lfo * 0.85)),
                    2 => (read_hd(buf_l, 0.37, -half_widen + lfo), read_hd(buf_r, 0.37, half_widen - lfo * 0.85)),
                    3 => (
                        0.6 * (read_hd(buf_l, 1.0, -half_widen + lfo) + read_hd(buf_l, 0.67, -half_widen + lfo)),
                        0.6 * (read_hd(buf_r, 1.0, half_widen - lfo * 0.85) + read_hd(buf_r, 0.67, half_widen - lfo * 0.85)),
                    ),
                    4 => (
                        0.6 * (read_hd(buf_l, 0.67, -half_widen + lfo) + read_hd(buf_l, 0.37, -half_widen + lfo)),
                        0.6 * (read_hd(buf_r, 0.67, half_widen - lfo * 0.85) + read_hd(buf_r, 0.37, half_widen - lfo * 0.85)),
                    ),
                    _ => (
                        0.45 * (read_hd(buf_l, 1.0, -half_widen + lfo) + read_hd(buf_l, 0.67, -half_widen + lfo) + read_hd(buf_l, 0.37, -half_widen + lfo)),
                        0.45 * (read_hd(buf_r, 1.0, half_widen - lfo * 0.85) + read_hd(buf_r, 0.67, half_widen - lfo * 0.85) + read_hd(buf_r, 0.37, half_widen - lfo * 0.85)),
                    ),
                }
            } else {
                let tap_l = (tap_s - half_widen + lfo).clamp(1.0, max_tap);
                let tap_r = (tap_s * r_ratio + half_widen - lfo * 0.85).clamp(1.0, max_tap);
                if xfade < 1.0 {
                    let alt_l = (tap_alt - half_widen + lfo).clamp(1.0, max_tap);
                    let alt_r = (tap_alt * r_ratio + half_widen - lfo * 0.85).clamp(1.0, max_tap);
                    let nl = read_cubic_hermite_pow2::<_, DELAY_BUF_MASK>(buf_l, idx, tap_l);
                    let nr = read_cubic_hermite_pow2::<_, DELAY_BUF_MASK>(buf_r, idx, tap_r);
                    let ol = read_cubic_hermite_pow2::<_, DELAY_BUF_MASK>(buf_l, idx, alt_l);
                    let or = read_cubic_hermite_pow2::<_, DELAY_BUF_MASK>(buf_r, idx, alt_r);
                    (ol * (1.0 - xfade) + nl * xfade, or * (1.0 - xfade) + nr * xfade)
                } else {
                    (
                        read_cubic_hermite_pow2::<_, DELAY_BUF_MASK>(buf_l, idx, tap_l),
                        read_cubic_hermite_pow2::<_, DELAY_BUF_MASK>(buf_r, idx, tap_r),
                    )
                }
            };

            blk_pk = blk_pk.max(dl.abs().max(dr.abs()));
            if !trails_mute_in {
                let active_in = if route == 1 {
                    l.abs()
                } else if route == 2 {
                    r.abs()
                } else {
                    l.abs().max(r.abs())
                };
                blk_pk = blk_pk.max(active_in);
                if duck_on {
                    let c = if active_in > duck_env { 0.015 } else { 0.00035 };
                    duck_env = flush_denorm(duck_env + c * (active_in - duck_env));
                }
            }
            // Feedback HPF -> LPF -> Tape/BBD soft saturation
            hpf_l = flush_denorm(hpf_l + hp_a * (dl - hpf_l));
            hpf_r = flush_denorm(hpf_r + hp_a * (dr - hpf_r));
            let hp_l = dl - hpf_l;
            let hp_r = dr - hpf_r;
            lpf_l = flush_denorm(lpf_l + lp_a * (hp_l - lpf_l));
            lpf_r = flush_denorm(lpf_r + lp_a * (hp_r - lpf_r));
            let (fb_sig_l, fb_sig_r) = if model == 3 {
                let sl = fast_tanh(lpf_l * tape_sat + tape_bias) - tape_bias_tanh;
                let sr_v = fast_tanh(lpf_r * tape_sat + tape_bias) - tape_bias_tanh;
                (sl, sr_v)
            } else if model == 1 {
                // BBD compander soft saturation + progressive bucket damping
                (fast_tanh(lpf_l * bbd_sat), fast_tanh(lpf_r * bbd_sat))
            } else {
                (soft_limit(lpf_l * dig_sat), soft_limit(lpf_r * dig_sat))
            };

            let in_l = if trails_mute_in || route == 2 { 0.0 } else { *l };
            let in_r = if trails_mute_in || route == 1 { 0.0 } else { *r };
            let (w_l, w_r) = if route == 0 {
                (
                    in_l + fb_s * (fb_sig_l * self_g + fb_sig_r * ping_amt),
                    in_r + fb_s * (fb_sig_r * self_g + fb_sig_l * ping_amt),
                )
            } else {
                (in_l + fb_s * fb_sig_l, in_r + fb_s * fb_sig_r)
            };

            buf_l[idx] = w_l.clamp(-3.5, 3.5);
            buf_r[idx] = w_r.clamp(-3.5, 3.5);
            idx = (idx + 1) & DELAY_BUF_MASK;

            if model == 1 {
                dl = lpf_l;
                dr = lpf_r;
            } else {
                dl = lpf_l * 0.65 + dl * 0.35;
                dr = lpf_r * 0.65 + dr * 0.35;
            }
            let duck_att = if duck_on { (1.0 / (1.0 + duck_env * 8.5)).clamp(0.18, 1.0) } else { 1.0 };
            let wet_g = mix_s * duck_att;
            if route != 2 {
                *l += dl * wet_g;
            }
            if route != 1 {
                *r += dr * wet_g;
            }
        }
        }

        lfo_ph = wrap01_any(lfo_ph + mod_inc * (left.len() as f32));
        if model == 3 {
            fl_ph = wrap01_any(fl_ph + flutter_inc * (left.len() as f32));
        }
        self.delay_idx[bank] = idx;
        self.delay_tap_smooth[bank] = tap_s;
        self.delay_xfade[bank] = xfade;
        self.delay_tap_r_smooth[bank] = tap_r_s;
        self.delay_xfade_r[bank] = xfade_r;
        self.delay_lfo_phase[bank] = lfo_ph;
        self.delay_flutter_phase[bank] = fl_ph;
        self.delay_hpf_l[bank] = hpf_l;
        self.delay_hpf_r[bank] = hpf_r;
        self.delay_lpf_l[bank] = lpf_l;
        self.delay_lpf_r[bank] = lpf_r;
        self.delay_mix_smooth[bank] = mix_s;
        self.delay_fb_smooth[bank] = fb_s;
        self.dly_duck_env[bank] = duck_env;
        self.dly_ep3_hp_l[bank] = ep3_l;
        self.dly_ep3_hp_r[bank] = ep3_r;
        self.delay_tail_energy[bank] = blk_pk.max(self.delay_tail_energy[bank] * 0.985);
    }

    /// 8-Channel Modulated Hadamard FDN Reverb with Pre-Delay, 4-Stage Diffuser, RT60 Decay Math,
    /// Tank Damping, Wet Lo/Hi Cut, Spring Drip, Ambient Shimmer (+12st), and Trails.
    #[cfg_attr(target_os = "none", unsafe(link_section = ".text.itcm_dsp"))]
    fn run_stereo_reverb(
        &mut self,
        model: usize,
        bank: usize,
        left: &mut [f32],
        right: &mut [f32],
        p: &[f32],
        route: u8,
        trails_mute_in: bool,
    ) {
        let rvb_stereo = p[crate::RVB_STEREO_PARAM_IDX].is_finite()
            && p[crate::RVB_STEREO_PARAM_IDX] >= 0.5;
        if !rvb_stereo && route == 0 {
            self.run_mono_reverb(model, bank, left, right, p, trails_mute_in);
            return;
        }
        let bank = bank.min(FX_BANKS - 1);
        const DIFF_LENS_L: [usize; 4] = [142, 211, 379, 521];
        const DIFF_LENS_R: [usize; 4] = [157, 227, 397, 547];
        const FDN_BASE_PRIMES: [usize; 8] = [1151, 1453, 1811, 2237, 2671, 3163, 3697, 4219];

        let sr = self.sample_rate.max(44_100) as f32;
        let mix = norm_0_100(p[0]);
        let decay_ms = if p[1].is_finite() { p[1].clamp(100.0, 20000.0) } else { 1800.0 };
        let pre_ms = if p[2].is_finite() { p[2].clamp(0.0, 250.0) } else { 20.0 };
        let damp_hz = if p[3].is_finite() { p[3].clamp(500.0, 16000.0) } else { 5500.0 };
        let diff = norm_0_100(p[4]);
        let mod_rate = if p[5].is_finite() { p[5].clamp(0.1, 5.0) } else { 0.6 };
        let mod_depth = norm_0_100(p[6]);
        let locut_hz = if p[7].is_finite() { p[7].clamp(20.0, 600.0) } else { 120.0 };
        let hicut_hz = if p[8].is_finite() { p[8].clamp(1000.0, 20000.0) } else { 9000.0 };
        let spec_amt = norm_0_100(p[10]);
        let rvb_modern = model <= 2 && p[10].is_finite() && p[10] >= 0.5;
        let spring_2 = model == 3 && p[11].is_finite() && p[11] >= 0.5;
        let shim_int = if model == 4 && p[11].is_finite() {
            (p[11].clamp(0.0, 2.0) + 0.5) as usize
        } else {
            0
        };

        let pd_target = (pre_ms * 0.001 * sr).clamp(0.0, (RVB_PD_LEN - 8) as f32);
        if self.rvb_pd_smooth[bank] < 0.0 {
            self.rvb_pd_smooth[bank] = pd_target;
        }
        let rt60_key = ((model as u64) << 48)
            | ((u64::from(rvb_modern)) << 44)
            | ((u64::from(spring_2)) << 43)
            | ((self.sample_rate.max(44_100) as u64) << 24)
            | ((decay_ms * 10.0 + 0.5) as u64);
        let (fdn_lens, fdn_lens_f32, g_rt60) = if self.rvb_rt60_key[bank] == rt60_key {
            (
                self.rvb_fdn_lens[bank],
                self.rvb_fdn_lens_f32[bank],
                self.rvb_g_rt60[bank],
            )
        } else {
            let room_scale = match model {
                1 => if rvb_modern { 1.12 } else { 1.00 }, // Dynamic Hall
                2 => if rvb_modern { 0.78 } else { 0.68 }, // Studio Plate
                3 => if spring_2 { 0.44 } else { 0.56 },   // 2-Spring vs 3-Spring Tank
                4 => 1.15,                                 // Ambient Shimmer
                _ => if rvb_modern { 0.56 } else { 0.48 }, // Tight Room / Chamber
            };
            let mut lens = [0usize; 8];
            let mut lens_f32 = [0.0f32; 8];
            let mut rt60 = [0.0f32; 8];
            let rt60_s = decay_ms * 0.001;
            for c in 0..8 {
                let l_samp = ((FDN_BASE_PRIMES[c] as f32 * room_scale) as usize)
                    .clamp(256, RVB_FDN_LEN - 32);
                lens[c] = l_samp;
                lens_f32[c] = l_samp as f32;
                let delay_s = (l_samp as f32) / sr;
                let g_cap = if model == 4 { 0.96 } else { 0.985 };
                rt60[c] = exp10_db(-60.0 * delay_s / rt60_s).clamp(0.05, g_cap);
            }
            self.rvb_rt60_key[bank] = rt60_key;
            self.rvb_fdn_lens[bank] = lens;
            self.rvb_fdn_lens_f32[bank] = lens_f32;
            self.rvb_g_rt60[bank] = rt60;
            (lens, lens_f32, rt60)
        };

        let diff_g = match model {
            3 => -(if spring_2 { 0.62 } else { 0.52 } * diff + 0.14 * spec_amt).clamp(0.0, 0.76),
            _ => (0.58 * diff).clamp(0.0, 0.68),
        };
        let eff_damp_hz = if rvb_modern { (damp_hz * 1.45).min(16_000.0) } else { damp_hz };
        let eff_hi_hz = if rvb_modern { (hicut_hz * 1.35).min(20_000.0) } else { hicut_hz };
        let damp_a_tgt = one_pole_hz_coeff(eff_damp_hz, sr);
        let lo_a = one_pole_hz_coeff(locut_hz, sr);
        let hi_a = one_pole_hz_coeff(eff_hi_hz, sr);
        let mod_inc = mod_rate / sr;
        let mod_amp = mod_depth * (sr * 0.00022); // up to ~10.5 samples smooth pitch wander
        let is_shimmer = model == 4 && (spec_amt > 0.005 || self.rvb_shim_smooth[bank] > 0.002);
        let is_spring = model == 3;
        let shimmer_mix_tgt = if model == 4 { (spec_amt * 0.22).clamp(0.0, 0.24) } else { 0.0 };
        let dry_gain_tgt = if mix >= 0.995 { 0.0 } else { fast_cos_rad(mix * FRAC_PI_2) };
        let wet_gain_tgt = fast_sin_rad(mix * FRAC_PI_2) * 0.95;
        let g_scale_tgt = (1.0 - 0.045 * spec_amt * u8::from(model == 4) as f32).clamp(0.88, 1.0);
        let sm_alpha = one_pole_ms_coeff(20.0, sr);
        let mut g_scale_s = if self.rvb_g_smooth[bank] < 0.0 || !self.rvb_g_smooth[bank].is_finite() { g_scale_tgt } else { self.rvb_g_smooth[bank] };
        let mut shim_s = if self.rvb_shim_smooth[bank] < 0.0 || !self.rvb_shim_smooth[bank].is_finite() { shimmer_mix_tgt } else { self.rvb_shim_smooth[bank] };
        let mut damp_a_s = if self.rvb_damp_smooth[bank] < 0.0 || !self.rvb_damp_smooth[bank].is_finite() { damp_a_tgt } else { self.rvb_damp_smooth[bank] };
        let mut wet_s = if self.rvb_wet_smooth[bank] < 0.0 || !self.rvb_wet_smooth[bank].is_finite() { wet_gain_tgt } else { self.rvb_wet_smooth[bank] };
        let mut dry_s = if self.rvb_dry_smooth[bank] < 0.0 || !self.rvb_dry_smooth[bank].is_finite() { dry_gain_tgt } else { self.rvb_dry_smooth[bank] };
        let mut shim_dc_xl = if self.rvb_shim_dc_x_l[bank].is_finite() { self.rvb_shim_dc_x_l[bank] } else { 0.0 };
        let mut shim_dc_yl = if self.rvb_shim_dc_y_l[bank].is_finite() { self.rvb_shim_dc_y_l[bank] } else { 0.0 };
        let mut shim_dc_xr = if self.rvb_shim_dc_x_r[bank].is_finite() { self.rvb_shim_dc_x_r[bank] } else { 0.0 };
        let mut shim_dc_yr = if self.rvb_shim_dc_y_r[bank].is_finite() { self.rvb_shim_dc_y_r[bank] } else { 0.0 };
        let shim_dc_r = (1.0 - (TAU * 80.0 / sr)).clamp(0.95, 0.995);

        let lines = self.fx_lines.get_mut();
        let hot = self.hot_lines.get_mut();
        let pd_l = &mut lines.rvb_predelay_l[bank];
        let pd_r = &mut lines.rvb_predelay_r[bank];
        let diff_l = &mut hot.rvb_diff_l[bank];
        let diff_r = &mut hot.rvb_diff_r[bank];
        let fdn_buf = &mut lines.rvb_fdn[bank];
        let shim_buf_l = &mut lines.rvb_shim_l[bank];
        let shim_buf_r = &mut lines.rvb_shim_r[bank];
        let mut pd_idx = self.rvb_pd_idx[bank] & RVB_PD_MASK;
        let mut pd_s = self.rvb_pd_smooth[bank];
        let mut lfo_ph = self.rvb_lfo_phase[bank];
        let mut shim_ph = self.rvb_shim_phase[bank];
        let mut shim_ph2 = self.rvb_shim_phase2[bank];
        let mut shim_idx = self.rvb_shim_idx[bank] & RVB_SHIM_MASK;
        let mut diff_idx = [
            self.rvb_diff_idx[bank][0] & RVB_DIFF_MASK,
            self.rvb_diff_idx[bank][1] & RVB_DIFF_MASK,
            self.rvb_diff_idx[bank][2] & RVB_DIFF_MASK,
            self.rvb_diff_idx[bank][3] & RVB_DIFF_MASK,
        ];
        let mut fdn_idx = self.rvb_fdn_idx[bank];
        for idx in &mut fdn_idx {
            *idx &= RVB_FDN_MASK;
        }
        let mut damp_lp = self.rvb_damp_lp[bank];
        let mut locut_l = self.rvb_locut_l[bank];
        let mut locut_r = self.rvb_locut_r[bank];
        let mut hicut_l = self.rvb_hicut_l[bank];
        let mut hicut_r = self.rvb_hicut_r[bank];
        let mut dc_xl = self.rvb_dc_x_l[bank];
        let mut dc_yl = self.rvb_dc_y_l[bank];
        let mut dc_xr = self.rvb_dc_x_r[bank];
        let mut dc_yr = self.rvb_dc_y_r[bank];
        let mut shim_lpl = self.rvb_shim_lp_l[bank];
        let mut shim_lpr = self.rvb_shim_lp_r[bank];
        let mut blk_pk = 0.0f32;
        let mod_active = mod_amp > 0.02;
        let step_s = fast_sin(mod_inc);
        let step_c = fast_sin(wrap01_inc(mod_inc + 0.25));
        let mut lfo_s = fast_sin(lfo_ph);
        let mut lfo_c = fast_sin(wrap01_inc(lfo_ph + 0.25));
        let drip = 0.52 * spec_amt;
        let diff_dry_wt = 0.22 * (0.35 + 0.65 * diff);
        const S45: f32 = core::f32::consts::FRAC_1_SQRT_2;
        let smooth_active = (pd_target - pd_s).abs() >= 1.0e-4
            || (g_scale_tgt - g_scale_s).abs() >= 1.0e-5
            || (shimmer_mix_tgt - shim_s).abs() >= 1.0e-5
            || (damp_a_tgt - damp_a_s).abs() >= 1.0e-5
            || (wet_gain_tgt - wet_s).abs() >= 1.0e-5
            || (dry_gain_tgt - dry_s).abs() >= 1.0e-5;
        let mut g_eff_fix = [0.0f32; 8];
        if !smooth_active {
            pd_s = pd_target;
            g_scale_s = g_scale_tgt;
            shim_s = shimmer_mix_tgt;
            damp_a_s = damp_a_tgt;
            wet_s = wet_gain_tgt;
            dry_s = dry_gain_tgt;
            for c in 0..8 {
                g_eff_fix[c] = (g_rt60[c] * g_scale_s).min(0.96);
            }
        }

        for (l, r) in left.iter_mut().zip(right.iter_mut()) {
            let in_l = if trails_mute_in || route == 2 || !(*l).is_finite() { 0.0 } else { *l };
            let in_r = if trails_mute_in || route == 1 || !(*r).is_finite() { 0.0 } else { *r };
            if smooth_active {
                pd_s += 0.008 * (pd_target - pd_s);
                g_scale_s += sm_alpha * (g_scale_tgt - g_scale_s);
                shim_s += sm_alpha * (shimmer_mix_tgt - shim_s);
                damp_a_s += sm_alpha * (damp_a_tgt - damp_a_s);
                wet_s += sm_alpha * (wet_gain_tgt - wet_s);
                dry_s += sm_alpha * (dry_gain_tgt - dry_s);
            }

            pd_l[pd_idx] = in_l;
            pd_r[pd_idx] = in_r;
            let mut dl = if pd_s < 0.5 {
                in_l
            } else if smooth_active {
                read_cubic_hermite_pow2::<_, RVB_PD_MASK>(pd_l, pd_idx, pd_s)
            } else {
                read_linear_pow2::<_, RVB_PD_MASK>(pd_l, pd_idx, pd_s)
            };
            let mut dr = if pd_s < 0.5 {
                in_r
            } else if smooth_active {
                read_cubic_hermite_pow2::<_, RVB_PD_MASK>(pd_r, pd_idx, pd_s)
            } else {
                read_linear_pow2::<_, RVB_PD_MASK>(pd_r, pd_idx, pd_s)
            };
            pd_idx = (pd_idx + 1) & RVB_PD_MASK;

            // 4-stage stereo all-pass diffuser (exact 0-sample early reflection path even at small diff)
            if diff > 0.01 {
                for a in 0..4 {
                    let w = diff_idx[a];
                    let rl = (w + RVB_DIFF_LEN - DIFF_LENS_L[a]) & RVB_DIFF_MASK;
                    let rr = (w + RVB_DIFF_LEN - DIFF_LENS_R[a]) & RVB_DIFF_MASK;
                    let ap_l = diff_l[a][rl];
                    let ap_r = diff_r[a][rr];
                    let vl = dl + diff_g * ap_l;
                    let vr = dr + diff_g * ap_r;
                    diff_l[a][w] = vl.clamp(-3.5, 3.5);
                    diff_r[a][w] = vr.clamp(-3.5, 3.5);
                    dl = ap_l - diff_g * vl;
                    dr = ap_r - diff_g * vr;
                    diff_idx[a] = (w + 1) & RVB_DIFF_MASK;
                }
            } else if is_spring {
                // 2-stage dispersive spring drip splash chirp even when diffusion is low
                for (stage, (dl_n, dr_n)) in [(67usize, 73usize), (97, 103)].iter().enumerate() {
                    let w = diff_idx[stage];
                    let ap_l = diff_l[stage][(w + RVB_DIFF_LEN - dl_n) & RVB_DIFF_MASK];
                    let ap_r = diff_r[stage][(w + RVB_DIFF_LEN - dr_n) & RVB_DIFF_MASK];
                    let vl = dl - drip * ap_l;
                    let vr = dr - drip * ap_r;
                    diff_l[stage][w] = vl.clamp(-3.5, 3.5);
                    diff_r[stage][w] = vr.clamp(-3.5, 3.5);
                    dl = ap_l + drip * vl;
                    dr = ap_r + drip * vr;
                    diff_idx[stage] = (w + 1) & RVB_DIFF_MASK;
                }
            }

            // Read 8 modulated FDN delay taps using quadrature octant LFO + zero-bounds-check linear interp
            let mut fdn_out = [0.0f32; 8];
            if mod_active {
                let ns = lfo_s * step_c + lfo_c * step_s;
                let nc = lfo_c * step_c - lfo_s * step_s;
                lfo_s = ns;
                lfo_c = nc;
                let sc0 = (lfo_s + lfo_c) * S45;
                let sc1 = (lfo_c - lfo_s) * S45;
                let lfo_8 = [lfo_s, sc0, lfo_c, sc1, -lfo_s, -sc0, -lfo_c, -sc1];
                for c in 0..8 {
                    let w = fdn_idx[c];
                    let mod_d = fdn_lens_f32[c] + mod_amp * lfo_8[c];
                    let s = read_linear_pow2::<_, RVB_FDN_MASK>(&fdn_buf[c], w, mod_d);
                    damp_lp[c] = flush_denorm(damp_lp[c] + damp_a_s * (s - damp_lp[c]));
                    let g = if smooth_active { (g_rt60[c] * g_scale_s).min(0.96) } else { g_eff_fix[c] };
                    fdn_out[c] = damp_lp[c] * g;
                }
            } else {
                for c in 0..8 {
                    let w = fdn_idx[c];
                    let r_pos = (w + RVB_FDN_LEN - fdn_lens[c]) & RVB_FDN_MASK;
                    let s = fdn_buf[c][r_pos];
                    damp_lp[c] = flush_denorm(damp_lp[c] + damp_a_s * (s - damp_lp[c]));
                    let g = if smooth_active { (g_rt60[c] * g_scale_s).min(0.96) } else { g_eff_fix[c] };
                    fdn_out[c] = damp_lp[c] * g;
                }
            }

            // 8x8 Walsh-Hadamard orthogonal feedback matrix (lossless factor 1/sqrt(8))
            let a0 = fdn_out[0] + fdn_out[1];
            let a1 = fdn_out[0] - fdn_out[1];
            let a2 = fdn_out[2] + fdn_out[3];
            let a3 = fdn_out[2] - fdn_out[3];
            let a4 = fdn_out[4] + fdn_out[5];
            let a5 = fdn_out[4] - fdn_out[5];
            let a6 = fdn_out[6] + fdn_out[7];
            let a7 = fdn_out[6] - fdn_out[7];
            let b0 = a0 + a2;
            let b1 = a1 + a3;
            let b2 = a0 - a2;
            let b3 = a1 - a3;
            let b4 = a4 + a6;
            let b5 = a5 + a7;
            let b6 = a4 - a6;
            let b7 = a5 - a7;
            const HAD_NORM: f32 = 0.353_553_39;
            let h = [
                (b0 + b4) * HAD_NORM,
                (b1 + b5) * HAD_NORM,
                (b2 + b6) * HAD_NORM,
                (b3 + b7) * HAD_NORM,
                (b0 - b4) * HAD_NORM,
                (b1 - b5) * HAD_NORM,
                (b2 - b6) * HAD_NORM,
                (b3 - b7) * HAD_NORM,
            ];

            // Optional Ambient Shimmer (`0=+12st`, `1=+12/+7`, `2=-12/+12`) dual-head grain shifter
            let tank_l = (fdn_out[0] - fdn_out[2] + fdn_out[4] - fdn_out[6]) * 0.5;
            let tank_r = (fdn_out[1] - fdn_out[3] + fdn_out[5] - fdn_out[7]) * 0.5;
            let (shim_l, shim_r) = if is_shimmer {
                const SG: f32 = 1024.0;
                const INV_SG: f32 = 1.0 / SG;
                const F5_INC: f32 = 0.498 * INV_SG;
                const SUB_INC: f32 = 0.5 * INV_SG;
                shim_buf_l[shim_idx] = tank_l;
                shim_buf_r[shim_idx] = tank_r;
                shim_ph = wrap01_inc(shim_ph + INV_SG);
                let ua = shim_ph;
                let ub = wrap01_inc(shim_ph + 0.5);
                let wa = 0.5 * (1.0 - fast_cos_rad(ua * TAU));
                let wb = 1.0 - wa;
                let mut sl = read_cubic_hermite_pow2::<_, RVB_SHIM_MASK>(shim_buf_l, shim_idx, 16.0 + (1.0 - ua) * SG) * wa
                    + read_cubic_hermite_pow2::<_, RVB_SHIM_MASK>(shim_buf_l, shim_idx, 16.0 + (1.0 - ub) * SG) * wb;
                let mut sr_v = read_cubic_hermite_pow2::<_, RVB_SHIM_MASK>(shim_buf_r, shim_idx, 16.0 + (1.0 - ua) * SG) * wa
                    + read_cubic_hermite_pow2::<_, RVB_SHIM_MASK>(shim_buf_r, shim_idx, 16.0 + (1.0 - ub) * SG) * wb;
                if shim_int == 1 {
                    shim_ph2 = wrap01_inc(shim_ph2 + F5_INC);
                    let u2a = shim_ph2;
                    let u2b = wrap01_inc(shim_ph2 + 0.5);
                    let w2a = 0.5 * (1.0 - fast_cos_rad(u2a * TAU));
                    let w2b = 1.0 - w2a;
                    let f5l = read_cubic_hermite_pow2::<_, RVB_SHIM_MASK>(shim_buf_l, shim_idx, 16.0 + (1.0 - u2a) * SG) * w2a
                        + read_cubic_hermite_pow2::<_, RVB_SHIM_MASK>(shim_buf_l, shim_idx, 16.0 + (1.0 - u2b) * SG) * w2b;
                    let f5r = read_cubic_hermite_pow2::<_, RVB_SHIM_MASK>(shim_buf_r, shim_idx, 16.0 + (1.0 - u2a) * SG) * w2a
                        + read_cubic_hermite_pow2::<_, RVB_SHIM_MASK>(shim_buf_r, shim_idx, 16.0 + (1.0 - u2b) * SG) * w2b;
                    sl = sl * 0.50 + f5l * 0.45;
                    sr_v = sr_v * 0.50 + f5r * 0.45;
                } else if shim_int == 2 {
                    shim_ph2 = wrap01_inc(shim_ph2 + SUB_INC);
                    let u2a = shim_ph2;
                    let u2b = wrap01_inc(shim_ph2 + 0.5);
                    let w2a = 0.5 * (1.0 - fast_cos_rad(u2a * TAU));
                    let w2b = 1.0 - w2a;
                    let sub_l = read_cubic_hermite_pow2::<_, RVB_SHIM_MASK>(shim_buf_l, shim_idx, 16.0 + u2a * SG) * w2a
                        + read_cubic_hermite_pow2::<_, RVB_SHIM_MASK>(shim_buf_l, shim_idx, 16.0 + u2b * SG) * w2b;
                    let sub_r = read_cubic_hermite_pow2::<_, RVB_SHIM_MASK>(shim_buf_r, shim_idx, 16.0 + u2a * SG) * w2a
                        + read_cubic_hermite_pow2::<_, RVB_SHIM_MASK>(shim_buf_r, shim_idx, 16.0 + u2b * SG) * w2b;
                    sl = sl * 0.48 + sub_l * 0.47;
                    sr_v = sr_v * 0.48 + sub_r * 0.47;
                }
                shim_idx = (shim_idx + 1) & RVB_SHIM_MASK;
                let hp_l = sl - shim_dc_xl + shim_dc_r * shim_dc_yl;
                shim_dc_xl = sl;
                shim_dc_yl = if hp_l.is_finite() { flush_denorm(hp_l) } else { 0.0 };
                let hp_r = sr_v - shim_dc_xr + shim_dc_r * shim_dc_yr;
                shim_dc_xr = sr_v;
                shim_dc_yr = if hp_r.is_finite() { flush_denorm(hp_r) } else { 0.0 };
                shim_lpl = flush_denorm(shim_lpl + 0.30 * (shim_dc_yl - shim_lpl));
                shim_lpr = flush_denorm(shim_lpr + 0.30 * (shim_dc_yr - shim_lpr));
                (fast_tanh(shim_lpl * 0.8) * shim_s, fast_tanh(shim_lpr * 0.8) * shim_s)
            } else {
                (0.0, 0.0)
            };

            let feed_l = dl * 0.25 + shim_l;
            let feed_r = dr * 0.25 + shim_r;
            for c in 0..8 {
                let w = fdn_idx[c];
                let inj = if (c & 1) == 0 { feed_l } else { feed_r };
                fdn_buf[c][w] = soft_sat_fdn(h[c] + inj);
                fdn_idx[c] = (w + 1) & RVB_FDN_MASK;
            }

            let raw_wet_l = tank_l * 0.78 + dl * diff_dry_wt;
            let raw_wet_r = tank_r * 0.78 + dr * diff_dry_wt;
            blk_pk = blk_pk.max(raw_wet_l.abs().max(raw_wet_r.abs()));
            if !trails_mute_in {
                blk_pk = blk_pk.max(in_l.abs().max(in_r.abs()));
            }

            // Wet Output Low Cut -> High Cut -> DC blocker
            locut_l = flush_denorm(locut_l + lo_a * (raw_wet_l - locut_l));
            locut_r = flush_denorm(locut_r + lo_a * (raw_wet_r - locut_r));
            let lc_l = raw_wet_l - locut_l;
            let lc_r = raw_wet_r - locut_r;
            hicut_l = flush_denorm(hicut_l + hi_a * (lc_l - hicut_l));
            hicut_r = flush_denorm(hicut_r + hi_a * (lc_r - hicut_r));

            let dc_ol = hicut_l - dc_xl + 0.9985 * dc_yl;
            dc_xl = hicut_l;
            dc_yl = flush_denorm(dc_ol);
            let dc_or = hicut_r - dc_xr + 0.9985 * dc_yr;
            dc_xr = hicut_r;
            dc_yr = flush_denorm(dc_or);

            if route != 2 {
                let y = *l * dry_s + dc_yl * wet_s;
                *l = if y.is_finite() { y.clamp(-1.5, 1.5) } else { 0.0 };
            }
            if route != 1 {
                let y = *r * dry_s + dc_yr * wet_s;
                *r = if y.is_finite() { y.clamp(-1.5, 1.5) } else { 0.0 };
            }
        }

        lfo_ph = wrap01_any(lfo_ph + mod_inc * (left.len() as f32));
        self.rvb_pd_idx[bank] = pd_idx;
        self.rvb_pd_smooth[bank] = pd_s;
        self.rvb_lfo_phase[bank] = lfo_ph;
        self.rvb_shim_phase[bank] = shim_ph;
        self.rvb_shim_phase2[bank] = shim_ph2;
        self.rvb_shim_idx[bank] = shim_idx;
        self.rvb_diff_idx[bank] = diff_idx;
        self.rvb_fdn_idx[bank] = fdn_idx;
        self.rvb_damp_lp[bank] = damp_lp;
        self.rvb_locut_l[bank] = locut_l;
        self.rvb_locut_r[bank] = locut_r;
        self.rvb_hicut_l[bank] = hicut_l;
        self.rvb_hicut_r[bank] = hicut_r;
        self.rvb_dc_x_l[bank] = dc_xl;
        self.rvb_dc_y_l[bank] = dc_yl;
        self.rvb_dc_x_r[bank] = dc_xr;
        self.rvb_dc_y_r[bank] = dc_yr;
        self.rvb_shim_lp_l[bank] = shim_lpl;
        self.rvb_shim_lp_r[bank] = shim_lpr;
        self.rvb_shim_dc_x_l[bank] = shim_dc_xl;
        self.rvb_shim_dc_y_l[bank] = shim_dc_yl;
        self.rvb_shim_dc_x_r[bank] = shim_dc_xr;
        self.rvb_shim_dc_y_r[bank] = shim_dc_yr;
        self.rvb_g_smooth[bank] = g_scale_s;
        self.rvb_shim_smooth[bank] = shim_s;
        self.rvb_damp_smooth[bank] = damp_a_s;
        self.rvb_wet_smooth[bank] = wet_s;
        self.rvb_dry_smooth[bank] = dry_s;
        self.rvb_tail_energy[bank] = blk_pk.max(self.rvb_tail_energy[bank] * 0.985);
    }

    /// True-Mono 4-Channel Hadamard FDN Reverb (`Out Mode = Mono`): halves pre-delay, diffuser, FDN,
    /// shimmer, and wet filter work (`~45-50%` fewer cycles; Flash/SDRAM resident to keep ITCM lean).
    #[cfg_attr(target_os = "none", unsafe(link_section = ".text.itcm_dsp"))]
    #[inline(never)]
    fn run_mono_reverb(
        &mut self,
        model: usize,
        bank: usize,
        left: &mut [f32],
        right: &mut [f32],
        p: &[f32],
        trails_mute_in: bool,
    ) {
        let bank = bank.min(FX_BANKS - 1);
        const DIFF_LENS_L: [usize; 4] = [142, 211, 379, 521];
        const FDN_BASE_PRIMES: [usize; 8] = [1151, 1453, 1811, 2237, 2671, 3163, 3697, 4219];

        let sr = self.sample_rate.max(44_100) as f32;
        let mix = norm_0_100(p[0]);
        let decay_ms = if p[1].is_finite() { p[1].clamp(100.0, 20000.0) } else { 1800.0 };
        let pre_ms = if p[2].is_finite() { p[2].clamp(0.0, 250.0) } else { 20.0 };
        let damp_hz = if p[3].is_finite() { p[3].clamp(500.0, 16000.0) } else { 5500.0 };
        let diff = norm_0_100(p[4]);
        let mod_rate = if p[5].is_finite() { p[5].clamp(0.1, 5.0) } else { 0.6 };
        let mod_depth = norm_0_100(p[6]);
        let locut_hz = if p[7].is_finite() { p[7].clamp(20.0, 600.0) } else { 120.0 };
        let hicut_hz = if p[8].is_finite() { p[8].clamp(1000.0, 20000.0) } else { 9000.0 };
        let spec_amt = norm_0_100(p[10]);
        let rvb_modern = model <= 2 && p[10].is_finite() && p[10] >= 0.5;
        let spring_2 = model == 3 && p[11].is_finite() && p[11] >= 0.5;

        let pd_target = (pre_ms * 0.001 * sr).clamp(0.0, (RVB_PD_LEN - 8) as f32);
        if self.rvb_pd_smooth[bank] < 0.0 {
            self.rvb_pd_smooth[bank] = pd_target;
        }
        let rt60_key = ((model as u64) << 48)
            | ((u64::from(rvb_modern)) << 44)
            | ((u64::from(spring_2)) << 43)
            | ((self.sample_rate.max(44_100) as u64) << 24)
            | ((decay_ms * 10.0 + 0.5) as u64);
        let (fdn_lens, fdn_lens_f32, g_rt60) = if self.rvb_rt60_key[bank] == rt60_key {
            (
                self.rvb_fdn_lens[bank],
                self.rvb_fdn_lens_f32[bank],
                self.rvb_g_rt60[bank],
            )
        } else {
            let room_scale = match model {
                1 => if rvb_modern { 1.12 } else { 1.00 },
                2 => if rvb_modern { 0.78 } else { 0.68 },
                3 => if spring_2 { 0.44 } else { 0.56 },
                4 => 1.15,
                _ => if rvb_modern { 0.56 } else { 0.48 },
            };
            let mut lens = [0usize; 8];
            let mut lens_f32 = [0.0f32; 8];
            let mut rt60 = [0.0f32; 8];
            let rt60_s = decay_ms * 0.001;
            for c in 0..8 {
                let l_samp = ((FDN_BASE_PRIMES[c] as f32 * room_scale) as usize)
                    .clamp(256, RVB_FDN_LEN - 32);
                lens[c] = l_samp;
                lens_f32[c] = l_samp as f32;
                let delay_s = (l_samp as f32) / sr;
                let g_cap = if model == 4 { 0.96 } else { 0.985 };
                rt60[c] = exp10_db(-60.0 * delay_s / rt60_s).clamp(0.05, g_cap);
            }
            self.rvb_rt60_key[bank] = rt60_key;
            self.rvb_fdn_lens[bank] = lens;
            self.rvb_fdn_lens_f32[bank] = lens_f32;
            self.rvb_g_rt60[bank] = rt60;
            (lens, lens_f32, rt60)
        };

        let diff_g = match model {
            3 => -(if spring_2 { 0.62 } else { 0.52 } * diff + 0.14 * spec_amt).clamp(0.0, 0.76),
            _ => (0.58 * diff).clamp(0.0, 0.68),
        };
        let eff_damp_hz = if rvb_modern { (damp_hz * 1.45).min(16_000.0) } else { damp_hz };
        let eff_hi_hz = if rvb_modern { (hicut_hz * 1.35).min(20_000.0) } else { hicut_hz };
        let damp_a_tgt = one_pole_hz_coeff(eff_damp_hz, sr);
        let lo_a = one_pole_hz_coeff(locut_hz, sr);
        let hi_a = one_pole_hz_coeff(eff_hi_hz, sr);
        let mod_inc = mod_rate / sr;
        let mod_amp = mod_depth * (sr * 0.00022);
        let is_shimmer = model == 4 && (spec_amt > 0.005 || self.rvb_shim_smooth[bank] > 0.002);
        let is_spring = model == 3;
        let shimmer_mix_tgt = if model == 4 { (spec_amt * 0.22).clamp(0.0, 0.24) } else { 0.0 };
        let dry_gain_tgt = if mix >= 0.995 { 0.0 } else { fast_cos_rad(mix * FRAC_PI_2) };
        let wet_gain_tgt = fast_sin_rad(mix * FRAC_PI_2) * 0.95;
        let g_scale_tgt = (1.0 - 0.045 * spec_amt * u8::from(model == 4) as f32).clamp(0.88, 1.0);
        let mut g_scale_s = if self.rvb_g_smooth[bank] < 0.0 || !self.rvb_g_smooth[bank].is_finite() { g_scale_tgt } else { self.rvb_g_smooth[bank] };
        let mut shim_s = if self.rvb_shim_smooth[bank] < 0.0 || !self.rvb_shim_smooth[bank].is_finite() { shimmer_mix_tgt } else { self.rvb_shim_smooth[bank] };
        let mut damp_a_s = if self.rvb_damp_smooth[bank] < 0.0 || !self.rvb_damp_smooth[bank].is_finite() { damp_a_tgt } else { self.rvb_damp_smooth[bank] };
        let mut wet_s = if self.rvb_wet_smooth[bank] < 0.0 || !self.rvb_wet_smooth[bank].is_finite() { wet_gain_tgt } else { self.rvb_wet_smooth[bank] };
        let mut dry_s = if self.rvb_dry_smooth[bank] < 0.0 || !self.rvb_dry_smooth[bank].is_finite() { dry_gain_tgt } else { self.rvb_dry_smooth[bank] };

        let lines = self.fx_lines.get_mut();
        let hot = self.hot_lines.get_mut();
        let pd_l = &mut lines.rvb_predelay_l[bank];
        let diff_l = &mut hot.rvb_diff_l[bank];
        let fdn_buf = &mut lines.rvb_fdn[bank];
        let mut pd_idx = self.rvb_pd_idx[bank] & RVB_PD_MASK;
        let mut pd_s = self.rvb_pd_smooth[bank];
        let mut lfo_ph = self.rvb_lfo_phase[bank];
        let mut diff_idx = [
            self.rvb_diff_idx[bank][0] & RVB_DIFF_MASK,
            self.rvb_diff_idx[bank][1] & RVB_DIFF_MASK,
            self.rvb_diff_idx[bank][2] & RVB_DIFF_MASK,
            self.rvb_diff_idx[bank][3] & RVB_DIFF_MASK,
        ];
        let mut fdn_idx = self.rvb_fdn_idx[bank];
        for idx in &mut fdn_idx {
            *idx &= RVB_FDN_MASK;
        }
        let mut damp_lp = self.rvb_damp_lp[bank];
        let mut locut_l = self.rvb_locut_l[bank];
        let mut hicut_l = self.rvb_hicut_l[bank];
        let mut dc_xl = self.rvb_dc_x_l[bank];
        let mut dc_yl = self.rvb_dc_y_l[bank];
        let mut blk_pk = 0.0f32;
        let mod_active = mod_amp > 0.02;
        let step_s = fast_sin(mod_inc);
        let step_c = fast_sin(wrap01_inc(mod_inc + 0.25));
        let mut lfo_s = fast_sin(lfo_ph);
        let mut lfo_c = fast_sin(wrap01_inc(lfo_ph + 0.25));
        let diff_dry_wt = 0.22 * (0.35 + 0.65 * diff);
        let smooth_active = (pd_target - pd_s).abs() >= 1.0e-4
            || (g_scale_tgt - g_scale_s).abs() >= 1.0e-5
            || (shimmer_mix_tgt - shim_s).abs() >= 1.0e-5
            || (damp_a_tgt - damp_a_s).abs() >= 1.0e-5
            || (wet_gain_tgt - wet_s).abs() >= 1.0e-5
            || (dry_gain_tgt - dry_s).abs() >= 1.0e-5;
        let mut g_eff_fix = [0.0f32; 4];
        if is_shimmer || smooth_active || is_spring {
            self.run_mono_reverb_slow(model, bank, left, right, p, trails_mute_in);
            return;
        }
        pd_s = pd_target;
        g_scale_s = g_scale_tgt;
        shim_s = shimmer_mix_tgt;
        damp_a_s = damp_a_tgt;
        wet_s = wet_gain_tgt;
        dry_s = dry_gain_tgt;
        for c in 0..4 {
            g_eff_fix[c] = (g_rt60[c] * g_scale_s).min(0.96);
        }

        // Lean steady-state mono reverb fast path (zero shimmer/spring/smooth branches, zero spills).
        let use_diff = diff > 0.01;
        for (l, r) in left.iter_mut().zip(right.iter_mut()) {
            let in_m = if trails_mute_in { 0.0 } else { 0.5 * (*l + *r) };
            pd_l[pd_idx] = in_m;
            let mut dl = if pd_s < 0.5 {
                in_m
            } else {
                read_linear_pow2::<_, RVB_PD_MASK>(pd_l, pd_idx, pd_s)
            };
            pd_idx = (pd_idx + 1) & RVB_PD_MASK;

            if use_diff {
                for a in 0..4 {
                    let w = diff_idx[a] & RVB_DIFF_MASK;
                    let rl = (w + RVB_DIFF_LEN - DIFF_LENS_L[a]) & RVB_DIFF_MASK;
                    let ap_l = diff_l[a][rl];
                    let vl = fma_f32(diff_g, ap_l, dl).clamp(-3.5, 3.5);
                    diff_l[a][w] = vl;
                    dl = fma_f32(-diff_g, vl, ap_l);
                    diff_idx[a] = (w + 1) & RVB_DIFF_MASK;
                }
            }

            let mut fdn_out = [0.0f32; 4];
            if mod_active {
                let ns = fma_f32(lfo_s, step_c, lfo_c * step_s);
                let nc = fma_f32(lfo_c, step_c, -lfo_s * step_s);
                lfo_s = ns;
                lfo_c = nc;
                let lfo_4 = [lfo_s, lfo_c, -lfo_s, -lfo_c];
                for c in 0..4 {
                    let w = fdn_idx[c] & RVB_FDN_MASK;
                    let mod_d = fma_f32(mod_amp, lfo_4[c], fdn_lens_f32[c]);
                    let s = read_linear_pow2::<_, RVB_FDN_MASK>(&fdn_buf[c], w, mod_d);
                    damp_lp[c] = flush_denorm(fma_f32(damp_a_s, s - damp_lp[c], damp_lp[c]));
                    fdn_out[c] = damp_lp[c] * g_eff_fix[c];
                }
            } else {
                for c in 0..4 {
                    let w = fdn_idx[c] & RVB_FDN_MASK;
                    let r_pos = (w + RVB_FDN_LEN - fdn_lens[c]) & RVB_FDN_MASK;
                    let s = fdn_buf[c][r_pos];
                    damp_lp[c] = flush_denorm(fma_f32(damp_a_s, s - damp_lp[c], damp_lp[c]));
                    fdn_out[c] = damp_lp[c] * g_eff_fix[c];
                }
            }

            let a0 = fdn_out[0] + fdn_out[1];
            let a1 = fdn_out[0] - fdn_out[1];
            let a2 = fdn_out[2] + fdn_out[3];
            let a3 = fdn_out[2] - fdn_out[3];
            let h = [(a0 + a2) * 0.5, (a1 + a3) * 0.5, (a0 - a2) * 0.5, (a1 - a3) * 0.5];
            let tank = (fdn_out[0] - fdn_out[1] + fdn_out[2] - fdn_out[3]) * 0.5;
            let feed = dl * 0.353_553_39;
            for c in 0..4 {
                let w = fdn_idx[c] & RVB_FDN_MASK;
                fdn_buf[c][w] = soft_sat_fdn(h[c] + feed);
                fdn_idx[c] = (w + 1) & RVB_FDN_MASK;
            }
            let raw_wet = fma_f32(tank, 0.78, dl * diff_dry_wt);
            let rw_abs = raw_wet.abs();
            if rw_abs > blk_pk { blk_pk = rw_abs; }
            locut_l = flush_denorm(fma_f32(lo_a, raw_wet - locut_l, locut_l));
            let lc_l = raw_wet - locut_l;
            hicut_l = flush_denorm(fma_f32(hi_a, lc_l - hicut_l, hicut_l));
            let dc_ol = fma_f32(0.9985, dc_yl, hicut_l - dc_xl);
            dc_xl = hicut_l;
            dc_yl = flush_denorm(dc_ol);
            let wet_out = dc_yl * wet_s;
            *l = fma_f32(*l, dry_s, wet_out).clamp(-1.5, 1.5);
            *r = fma_f32(*r, dry_s, wet_out).clamp(-1.5, 1.5);
        }

        lfo_ph = wrap01_any(lfo_ph + mod_inc * (left.len() as f32));
        self.rvb_pd_idx[bank] = pd_idx;
        self.rvb_pd_smooth[bank] = pd_s;
        self.rvb_lfo_phase[bank] = lfo_ph;
        self.rvb_diff_idx[bank] = diff_idx;
        self.rvb_fdn_idx[bank] = fdn_idx;
        self.rvb_damp_lp[bank] = damp_lp;
        self.rvb_locut_l[bank] = locut_l;
        self.rvb_locut_r[bank] = locut_l;
        self.rvb_hicut_l[bank] = hicut_l;
        self.rvb_hicut_r[bank] = hicut_l;
        self.rvb_dc_x_l[bank] = dc_xl;
        self.rvb_dc_y_l[bank] = dc_yl;
        self.rvb_dc_x_r[bank] = dc_xl;
        self.rvb_dc_y_r[bank] = dc_yl;
        self.rvb_g_smooth[bank] = g_scale_s;
        self.rvb_shim_smooth[bank] = shim_s;
        self.rvb_damp_smooth[bank] = damp_a_s;
        self.rvb_wet_smooth[bank] = wet_s;
        self.rvb_dry_smooth[bank] = dry_s;
        self.rvb_tail_energy[bank] = blk_pk.max(self.rvb_tail_energy[bank] * 0.985);
    }

    /// Cold Flash-resident slow path for mono reverb (shimmer, spring drip, or active parameter smoothing).
    #[cold]
    #[inline(never)]
    fn run_mono_reverb_slow(
        &mut self,
        model: usize,
        bank: usize,
        left: &mut [f32],
        right: &mut [f32],
        p: &[f32],
        trails_mute_in: bool,
    ) {
        let bank = bank.min(FX_BANKS - 1);
        const DIFF_LENS_L: [usize; 4] = [142, 211, 379, 521];
        const FDN_BASE_PRIMES: [usize; 8] = [1151, 1453, 1811, 2237, 2671, 3163, 3697, 4219];

        let sr = self.sample_rate.max(44_100) as f32;
        let mix = norm_0_100(p[0]);
        let decay_ms = if p[1].is_finite() { p[1].clamp(100.0, 20000.0) } else { 1800.0 };
        let pre_ms = if p[2].is_finite() { p[2].clamp(0.0, 250.0) } else { 20.0 };
        let damp_hz = if p[3].is_finite() { p[3].clamp(500.0, 16000.0) } else { 5500.0 };
        let diff = norm_0_100(p[4]);
        let mod_rate = if p[5].is_finite() { p[5].clamp(0.1, 5.0) } else { 0.6 };
        let mod_depth = norm_0_100(p[6]);
        let locut_hz = if p[7].is_finite() { p[7].clamp(20.0, 600.0) } else { 120.0 };
        let hicut_hz = if p[8].is_finite() { p[8].clamp(1000.0, 20000.0) } else { 9000.0 };
        let spec_amt = norm_0_100(p[10]);
        let rvb_modern = model <= 2 && p[10].is_finite() && p[10] >= 0.5;
        let spring_2 = model == 3 && p[11].is_finite() && p[11] >= 0.5;
        let shim_int = if model == 4 && p[11].is_finite() {
            (p[11].clamp(0.0, 2.0) + 0.5) as usize
        } else {
            0
        };
        let pd_target = (pre_ms * 0.001 * sr).clamp(0.0, (RVB_PD_LEN - 8) as f32);
        if self.rvb_pd_smooth[bank] < 0.0 {
            self.rvb_pd_smooth[bank] = pd_target;
        }

        let rt60_key = ((model as u64) << 48)
            | ((u64::from(rvb_modern)) << 44)
            | ((u64::from(spring_2)) << 43)
            | ((self.sample_rate.max(44_100) as u64) << 24)
            | ((decay_ms * 10.0 + 0.5) as u64);
        let (fdn_lens, fdn_lens_f32, g_rt60) = if self.rvb_rt60_key[bank] == rt60_key {
            (self.rvb_fdn_lens[bank], self.rvb_fdn_lens_f32[bank], self.rvb_g_rt60[bank])
        } else {
            let room_scale = match model {
                1 => if rvb_modern { 1.12 } else { 1.00 },
                2 => if rvb_modern { 0.78 } else { 0.68 },
                3 => if spring_2 { 0.44 } else { 0.56 },
                4 => 1.15,
                _ => if rvb_modern { 0.56 } else { 0.48 },
            };
            let mut lens = [0usize; 8];
            let mut lens_f32 = [0.0f32; 8];
            let mut rt60 = [0.0f32; 8];
            let rt60_s = decay_ms * 0.001;
            for c in 0..8 {
                let l_samp = ((FDN_BASE_PRIMES[c] as f32 * room_scale) as usize)
                    .clamp(256, RVB_FDN_LEN - 32);
                lens[c] = l_samp;
                lens_f32[c] = l_samp as f32;
                let delay_s = (l_samp as f32) / sr;
                let g_cap = if model == 4 { 0.96 } else { 0.985 };
                rt60[c] = exp10_db(-60.0 * delay_s / rt60_s).clamp(0.05, g_cap);
            }
            self.rvb_rt60_key[bank] = rt60_key;
            self.rvb_fdn_lens[bank] = lens;
            self.rvb_fdn_lens_f32[bank] = lens_f32;
            self.rvb_g_rt60[bank] = rt60;
            (lens, lens_f32, rt60)
        };

        let diff_g = match model {
            3 => -(if spring_2 { 0.62 } else { 0.52 } * diff + 0.14 * spec_amt).clamp(0.0, 0.76),
            _ => (0.58 * diff).clamp(0.0, 0.68),
        };
        let eff_damp_hz = if rvb_modern { (damp_hz * 1.45).min(16_000.0) } else { damp_hz };
        let eff_hi_hz = if rvb_modern { (hicut_hz * 1.35).min(20_000.0) } else { hicut_hz };
        let damp_a_tgt = one_pole_hz_coeff(eff_damp_hz, sr);
        let lo_a = one_pole_hz_coeff(locut_hz, sr);
        let hi_a = one_pole_hz_coeff(eff_hi_hz, sr);
        let mod_inc = mod_rate / sr;
        let mod_amp = mod_depth * (sr * 0.00022);
        let is_shimmer = model == 4 && (spec_amt > 0.005 || self.rvb_shim_smooth[bank] > 0.002);
        let is_spring = model == 3;
        let shimmer_mix_tgt = if model == 4 { (spec_amt * 0.22).clamp(0.0, 0.24) } else { 0.0 };
        let dry_gain_tgt = if mix >= 0.995 { 0.0 } else { fast_cos_rad(mix * FRAC_PI_2) };
        let wet_gain_tgt = fast_sin_rad(mix * FRAC_PI_2) * 0.95;
        let g_scale_tgt = (1.0 - 0.045 * spec_amt * u8::from(model == 4) as f32).clamp(0.88, 1.0);
        let sm_alpha = one_pole_ms_coeff(20.0, sr);
        let mut g_scale_s = if self.rvb_g_smooth[bank] < 0.0 || !self.rvb_g_smooth[bank].is_finite() { g_scale_tgt } else { self.rvb_g_smooth[bank] };
        let mut shim_s = if self.rvb_shim_smooth[bank] < 0.0 || !self.rvb_shim_smooth[bank].is_finite() { shimmer_mix_tgt } else { self.rvb_shim_smooth[bank] };
        let mut damp_a_s = if self.rvb_damp_smooth[bank] < 0.0 || !self.rvb_damp_smooth[bank].is_finite() { damp_a_tgt } else { self.rvb_damp_smooth[bank] };
        let mut wet_s = if self.rvb_wet_smooth[bank] < 0.0 || !self.rvb_wet_smooth[bank].is_finite() { wet_gain_tgt } else { self.rvb_wet_smooth[bank] };
        let mut dry_s = if self.rvb_dry_smooth[bank] < 0.0 || !self.rvb_dry_smooth[bank].is_finite() { dry_gain_tgt } else { self.rvb_dry_smooth[bank] };
        let mut shim_dc_xl = if self.rvb_shim_dc_x_l[bank].is_finite() { self.rvb_shim_dc_x_l[bank] } else { 0.0 };
        let mut shim_dc_yl = if self.rvb_shim_dc_y_l[bank].is_finite() { self.rvb_shim_dc_y_l[bank] } else { 0.0 };
        let shim_dc_r = (1.0 - (TAU * 80.0 / sr)).clamp(0.95, 0.995);

        let lines = self.fx_lines.get_mut();
        let hot = self.hot_lines.get_mut();
        let pd_l = &mut lines.rvb_predelay_l[bank];
        let diff_l = &mut hot.rvb_diff_l[bank];
        let fdn_buf = &mut lines.rvb_fdn[bank];
        let shim_buf_l = &mut lines.rvb_shim_l[bank];
        let mut pd_idx = self.rvb_pd_idx[bank] & RVB_PD_MASK;
        let mut pd_s = self.rvb_pd_smooth[bank];
        let mut lfo_ph = self.rvb_lfo_phase[bank];
        let mut shim_ph = self.rvb_shim_phase[bank];
        let mut shim_ph2 = self.rvb_shim_phase2[bank];
        let mut shim_idx = self.rvb_shim_idx[bank] & RVB_SHIM_MASK;
        let mut diff_idx = [
            self.rvb_diff_idx[bank][0] & RVB_DIFF_MASK,
            self.rvb_diff_idx[bank][1] & RVB_DIFF_MASK,
            self.rvb_diff_idx[bank][2] & RVB_DIFF_MASK,
            self.rvb_diff_idx[bank][3] & RVB_DIFF_MASK,
        ];
        let mut fdn_idx = self.rvb_fdn_idx[bank];
        for idx in &mut fdn_idx {
            *idx &= RVB_FDN_MASK;
        }
        let mut damp_lp = self.rvb_damp_lp[bank];
        let mut locut_l = self.rvb_locut_l[bank];
        let mut hicut_l = self.rvb_hicut_l[bank];
        let mut dc_xl = self.rvb_dc_x_l[bank];
        let mut dc_yl = self.rvb_dc_y_l[bank];
        let mut shim_lpl = self.rvb_shim_lp_l[bank];
        let mut blk_pk = 0.0f32;
        let mod_active = mod_amp > 0.02;
        let step_s = fast_sin(mod_inc);
        let step_c = fast_sin(wrap01_inc(mod_inc + 0.25));
        let mut lfo_s = fast_sin(lfo_ph);
        let mut lfo_c = fast_sin(wrap01_inc(lfo_ph + 0.25));
        let drip = 0.52 * spec_amt;
        let diff_dry_wt = 0.22 * (0.35 + 0.65 * diff);
        let smooth_active = (pd_target - pd_s).abs() >= 1.0e-4
            || (g_scale_tgt - g_scale_s).abs() >= 1.0e-5
            || (shimmer_mix_tgt - shim_s).abs() >= 1.0e-5
            || (damp_a_tgt - damp_a_s).abs() >= 1.0e-5
            || (wet_gain_tgt - wet_s).abs() >= 1.0e-5
            || (dry_gain_tgt - dry_s).abs() >= 1.0e-5;
        let mut g_eff_fix = [0.0f32; 4];
        if !smooth_active {
            pd_s = pd_target;
            g_scale_s = g_scale_tgt;
            shim_s = shimmer_mix_tgt;
            damp_a_s = damp_a_tgt;
            wet_s = wet_gain_tgt;
            dry_s = dry_gain_tgt;
            for c in 0..4 {
                g_eff_fix[c] = (g_rt60[c] * g_scale_s).min(0.96);
            }
        }

        for (l, r) in left.iter_mut().zip(right.iter_mut()) {
            let in_m = if trails_mute_in || !(*l).is_finite() || !(*r).is_finite() { 0.0 } else { 0.5 * (*l + *r) };
            if smooth_active {
                pd_s += 0.008 * (pd_target - pd_s);
                g_scale_s += sm_alpha * (g_scale_tgt - g_scale_s);
                shim_s += sm_alpha * (shimmer_mix_tgt - shim_s);
                damp_a_s += sm_alpha * (damp_a_tgt - damp_a_s);
                wet_s += sm_alpha * (wet_gain_tgt - wet_s);
                dry_s += sm_alpha * (dry_gain_tgt - dry_s);
            }

            pd_l[pd_idx] = in_m;
            let mut dl = if pd_s < 0.5 {
                in_m
            } else if smooth_active {
                read_cubic_hermite_pow2::<_, RVB_PD_MASK>(pd_l, pd_idx, pd_s)
            } else {
                read_linear_pow2::<_, RVB_PD_MASK>(pd_l, pd_idx, pd_s)
            };
            pd_idx = (pd_idx + 1) & RVB_PD_MASK;

            if diff > 0.01 {
                for a in 0..4 {
                    let w = diff_idx[a];
                    let rl = (w + RVB_DIFF_LEN - DIFF_LENS_L[a]) & RVB_DIFF_MASK;
                    let ap_l = diff_l[a][rl];
                    let vl = dl + diff_g * ap_l;
                    diff_l[a][w] = vl.clamp(-3.5, 3.5);
                    dl = ap_l - diff_g * vl;
                    diff_idx[a] = (w + 1) & RVB_DIFF_MASK;
                }
            } else if is_spring {
                for (stage, &dl_n) in [67usize, 97usize].iter().enumerate() {
                    let w = diff_idx[stage];
                    let ap_l = diff_l[stage][(w + RVB_DIFF_LEN - dl_n) & RVB_DIFF_MASK];
                    let vl = dl - drip * ap_l;
                    diff_l[stage][w] = vl.clamp(-3.5, 3.5);
                    dl = ap_l + drip * vl;
                    diff_idx[stage] = (w + 1) & RVB_DIFF_MASK;
                }
            }

            let mut fdn_out = [0.0f32; 4];
            if mod_active {
                let ns = lfo_s * step_c + lfo_c * step_s;
                let nc = lfo_c * step_c - lfo_s * step_s;
                lfo_s = ns;
                lfo_c = nc;
                let lfo_4 = [lfo_s, lfo_c, -lfo_s, -lfo_c];
                for c in 0..4 {
                    let w = fdn_idx[c];
                    let mod_d = fdn_lens_f32[c] + mod_amp * lfo_4[c];
                    let s = read_linear_pow2::<_, RVB_FDN_MASK>(&fdn_buf[c], w, mod_d);
                    damp_lp[c] = flush_denorm(damp_lp[c] + damp_a_s * (s - damp_lp[c]));
                    let g = if smooth_active { (g_rt60[c] * g_scale_s).min(0.96) } else { g_eff_fix[c] };
                    fdn_out[c] = damp_lp[c] * g;
                }
            } else {
                for c in 0..4 {
                    let w = fdn_idx[c];
                    let r_pos = (w + RVB_FDN_LEN - fdn_lens[c]) & RVB_FDN_MASK;
                    let s = fdn_buf[c][r_pos];
                    damp_lp[c] = flush_denorm(damp_lp[c] + damp_a_s * (s - damp_lp[c]));
                    let g = if smooth_active { (g_rt60[c] * g_scale_s).min(0.96) } else { g_eff_fix[c] };
                    fdn_out[c] = damp_lp[c] * g;
                }
            }

            // 4x4 Walsh-Hadamard orthogonal feedback matrix (`1/sqrt(4) = 0.5`)
            let a0 = fdn_out[0] + fdn_out[1];
            let a1 = fdn_out[0] - fdn_out[1];
            let a2 = fdn_out[2] + fdn_out[3];
            let a3 = fdn_out[2] - fdn_out[3];
            let h = [
                (a0 + a2) * 0.5,
                (a1 + a3) * 0.5,
                (a0 - a2) * 0.5,
                (a1 - a3) * 0.5,
            ];

            let tank = (fdn_out[0] - fdn_out[1] + fdn_out[2] - fdn_out[3]) * 0.5;
            let shim = if is_shimmer {
                const SG: f32 = 1024.0;
                const INV_SG: f32 = 1.0 / SG;
                const F5_INC: f32 = 0.498 * INV_SG;
                const SUB_INC: f32 = 0.5 * INV_SG;
                shim_buf_l[shim_idx] = tank;
                shim_ph = wrap01_inc(shim_ph + INV_SG);
                let ua = shim_ph;
                let ub = wrap01_inc(shim_ph + 0.5);
                let wa = 0.5 * (1.0 - fast_cos_rad(ua * TAU));
                let wb = 1.0 - wa;
                let mut sl = read_cubic_hermite_pow2::<_, RVB_SHIM_MASK>(shim_buf_l, shim_idx, 16.0 + (1.0 - ua) * SG) * wa
                    + read_cubic_hermite_pow2::<_, RVB_SHIM_MASK>(shim_buf_l, shim_idx, 16.0 + (1.0 - ub) * SG) * wb;
                if shim_int == 1 {
                    shim_ph2 = wrap01_inc(shim_ph2 + F5_INC);
                    let u2a = shim_ph2;
                    let u2b = wrap01_inc(shim_ph2 + 0.5);
                    let w2a = 0.5 * (1.0 - fast_cos_rad(u2a * TAU));
                    let w2b = 1.0 - w2a;
                    let f5l = read_cubic_hermite_pow2::<_, RVB_SHIM_MASK>(shim_buf_l, shim_idx, 16.0 + (1.0 - u2a) * SG) * w2a
                        + read_cubic_hermite_pow2::<_, RVB_SHIM_MASK>(shim_buf_l, shim_idx, 16.0 + (1.0 - u2b) * SG) * w2b;
                    sl = sl * 0.50 + f5l * 0.45;
                } else if shim_int == 2 {
                    shim_ph2 = wrap01_inc(shim_ph2 + SUB_INC);
                    let u2a = shim_ph2;
                    let u2b = wrap01_inc(shim_ph2 + 0.5);
                    let w2a = 0.5 * (1.0 - fast_cos_rad(u2a * TAU));
                    let w2b = 1.0 - w2a;
                    let sub_l = read_cubic_hermite_pow2::<_, RVB_SHIM_MASK>(shim_buf_l, shim_idx, 16.0 + u2a * SG) * w2a
                        + read_cubic_hermite_pow2::<_, RVB_SHIM_MASK>(shim_buf_l, shim_idx, 16.0 + u2b * SG) * w2b;
                    sl = sl * 0.48 + sub_l * 0.47;
                }
                shim_idx = (shim_idx + 1) & RVB_SHIM_MASK;
                let hp_l = sl - shim_dc_xl + shim_dc_r * shim_dc_yl;
                shim_dc_xl = sl;
                shim_dc_yl = if hp_l.is_finite() { flush_denorm(hp_l) } else { 0.0 };
                shim_lpl = flush_denorm(shim_lpl + 0.30 * (shim_dc_yl - shim_lpl));
                fast_tanh(shim_lpl * 0.8) * shim_s
            } else {
                0.0
            };

            let feed = dl * 0.353_553_39 + shim;
            for c in 0..4 {
                let w = fdn_idx[c];
                fdn_buf[c][w] = soft_sat_fdn(h[c] + feed);
                fdn_idx[c] = (w + 1) & RVB_FDN_MASK;
            }

            let raw_wet = tank * 0.78 + dl * diff_dry_wt;
            blk_pk = blk_pk.max(raw_wet.abs());
            if !trails_mute_in {
                blk_pk = blk_pk.max(in_m.abs());
            }

            locut_l = flush_denorm(locut_l + lo_a * (raw_wet - locut_l));
            let lc_l = raw_wet - locut_l;
            hicut_l = flush_denorm(hicut_l + hi_a * (lc_l - hicut_l));
            let dc_ol = hicut_l - dc_xl + 0.9985 * dc_yl;
            dc_xl = hicut_l;
            dc_yl = flush_denorm(dc_ol);

            let wet_out = dc_yl * wet_s;
            let yl = *l * dry_s + wet_out;
            let yr = *r * dry_s + wet_out;
            *l = if yl.is_finite() { yl.clamp(-1.5, 1.5) } else { 0.0 };
            *r = if yr.is_finite() { yr.clamp(-1.5, 1.5) } else { 0.0 };
        }

        lfo_ph = wrap01_any(lfo_ph + mod_inc * (left.len() as f32));
        self.rvb_pd_idx[bank] = pd_idx;
        self.rvb_pd_smooth[bank] = pd_s;
        self.rvb_lfo_phase[bank] = lfo_ph;
        self.rvb_shim_phase[bank] = shim_ph;
        self.rvb_shim_phase2[bank] = shim_ph2;
        self.rvb_shim_idx[bank] = shim_idx;
        self.rvb_diff_idx[bank] = diff_idx;
        self.rvb_fdn_idx[bank] = fdn_idx;
        self.rvb_damp_lp[bank] = damp_lp;
        self.rvb_locut_l[bank] = locut_l;
        self.rvb_locut_r[bank] = locut_l;
        self.rvb_hicut_l[bank] = hicut_l;
        self.rvb_hicut_r[bank] = hicut_l;
        self.rvb_dc_x_l[bank] = dc_xl;
        self.rvb_dc_y_l[bank] = dc_yl;
        self.rvb_dc_x_r[bank] = dc_xl;
        self.rvb_dc_y_r[bank] = dc_yl;
        self.rvb_shim_lp_l[bank] = shim_lpl;
        self.rvb_shim_lp_r[bank] = shim_lpl;
        self.rvb_shim_dc_x_l[bank] = shim_dc_xl;
        self.rvb_shim_dc_y_l[bank] = shim_dc_yl;
        self.rvb_shim_dc_x_r[bank] = shim_dc_xl;
        self.rvb_shim_dc_y_r[bank] = shim_dc_yl;
        self.rvb_g_smooth[bank] = g_scale_s;
        self.rvb_shim_smooth[bank] = shim_s;
        self.rvb_damp_smooth[bank] = damp_a_s;
        self.rvb_wet_smooth[bank] = wet_s;
        self.rvb_dry_smooth[bank] = dry_s;
        self.rvb_tail_energy[bank] = blk_pk.max(self.rvb_tail_energy[bank] * 0.985);
    }

    #[inline(always)]
    fn tuner_buf_ref(&self) -> &[f32; TUNER_RING_LEN] {
        #[cfg(target_os = "none")]
        unsafe {
            &*SDRAM_TUNER_BUF.0.get()
        }
        #[cfg(not(target_os = "none"))]
        {
            &self.tuner_buf
        }
    }

    #[inline(always)]
    fn tuner_buf_mut(&mut self) -> &mut [f32; TUNER_RING_LEN] {
        #[cfg(target_os = "none")]
        unsafe {
            &mut *SDRAM_TUNER_BUF.0.get()
        }
        #[cfg(not(target_os = "none"))]
        {
            &mut self.tuner_buf
        }
    }

    /// Snapshots and 4x-decimates the 4096-sample circular tuner history buffer into 1024 samples
    /// (`85.3 ms` @ 48 kHz -> detects low bass & baritone fundamentals down to `~27.3 Hz`, covering `B0 30.87 Hz` & `A#1 58.27 Hz`).
    pub fn snapshot_tuner_decimated4(&self, out: &mut [f32; TUNER_DEC4_LEN]) {
        let base = self.tuner_idx & TUNER_RING_MASK;
        let ring = self.tuner_buf_ref();
        for (i, slot) in out.iter_mut().enumerate() {
            let idx = (base + (i << 2)) & TUNER_RING_MASK;
            *slot = 0.25
                * (ring[idx]
                    + ring[(idx + 1) & TUNER_RING_MASK]
                    + ring[(idx + 2) & TUNER_RING_MASK]
                    + ring[(idx + 3) & TUNER_RING_MASK]);
        }
    }

    /// Pushes external audio (e.g. USB playback) into the circular tuner ring buffer.
    pub fn push_tuner_block(&mut self, samples: &[f32]) {
        let mut ti = self.tuner_idx & TUNER_RING_MASK;
        let ring = self.tuner_buf_mut();
        for &s in samples {
            ring[ti] = if s.is_finite() { s } else { 0.0 };
            ti = (ti + 1) & TUNER_RING_MASK;
        }
        self.tuner_idx = ti;
    }

    /// Runs McLeod NSDF key-maximum + parabolic interpolation on a 1024-sample 4x-decimated buffer
    /// (covers `~27.3 Hz` A0/B0 through `~1200 Hz` D#6 with minimal stack footprint).
    #[inline(never)]
    pub fn detect_pitch_decimated4(
        dec: &[f32; TUNER_DEC4_LEN],
        sample_rate: u32,
        a4_hz: u16,
    ) -> Option<(f32, u8, i8, i8)> {
        Self::detect_pitch_decimated4_ext(dec, sample_rate, a4_hz, 0, 0)
    }

    /// Extended McLeod NSDF pitch detector supporting wider reference pitch (`430..=450 Hz`),
    /// cent offset (`-50..=+50`), and flat/drop transposition (`0..=4` semitones).
    #[inline(never)]
    pub fn detect_pitch_decimated4_ext(
        dec: &[f32; TUNER_DEC4_LEN],
        sample_rate: u32,
        a4_hz: u16,
        offset_cents: i8,
        flat_semitones: u8,
    ) -> Option<(f32, u8, i8, i8)> {
        const WIN: usize = 512;
        const MIN_LAG: usize = 10; // ~1200 Hz @ 12 kHz effective rate
        const MAX_LAG: usize = 440; // ~27.3 Hz @ 12 kHz effective rate (covers B0 30.87 Hz & A#1 58.27 Hz)
        const MAX_PEAKS: usize = 32;

        // Remove raw ADC DC bias so low-frequency zero-crossings are symmetric.
        let mut dc_sum = 0.0f32;
        for &s in dec.iter() {
            dc_sum += s;
        }
        let mean = dc_sum * (1.0 / TUNER_DEC4_LEN as f32);

        // Anchor signal gate & NSDF window at the NEWEST tail of the circular buffer so plucks
        // lock immediately (~21 ms for guitar notes) while still capturing full B0 (30.87 Hz) periods.
        const GATE_WIN: usize = 256;
        let mut energy = 0.0f32;
        for &s in &dec[TUNER_DEC4_LEN - GATE_WIN..] {
            let x = s - mean;
            energy += x * x;
        }
        if energy < (GATE_WIN as f32) * 2.5e-5 {
            return None;
        }

        let nsdf_at = |lag: usize| -> f32 {
            let mut acf = 0.0f32;
            let mut norm = 0.0f32;
            let head = TUNER_DEC4_LEN - 1;
            for j in 0..WIN {
                let a = dec[head - j] - mean;
                let b = dec[head - j - lag] - mean;
                acf += a * b;
                norm += a * a + b * b;
            }
            if norm > 1e-6 { 2.0 * acf / norm } else { 0.0 }
        };

        // McLeod Pitch Method: skip the lag-0 main lobe (wait until NSDF crosses <= 0), then
        // record the single key maximum of each positive lobe in a compact 256 B stack array.
        let mut peaks = [(0u16, 0.0f32); MAX_PEAKS];
        let mut peak_cnt = 0usize;
        let mut global_max = 0.0f32;
        let mut seen_neg = false;
        let mut in_pos = false;
        let mut lobe_best_lag = 0usize;
        let mut lobe_best_val = 0.0f32;

        for lag in 2..=MAX_LAG {
            let v = nsdf_at(lag);
            if !seen_neg {
                if v <= 0.0 {
                    seen_neg = true;
                }
                continue;
            }
            if v > 0.0 {
                if !in_pos || v > lobe_best_val {
                    in_pos = true;
                    lobe_best_lag = lag;
                    lobe_best_val = v;
                }
            } else if in_pos {
                if lobe_best_lag >= MIN_LAG && lobe_best_lag < MAX_LAG && peak_cnt < MAX_PEAKS {
                    peaks[peak_cnt] = (lobe_best_lag as u16, lobe_best_val);
                    peak_cnt += 1;
                    if lobe_best_val > global_max {
                        global_max = lobe_best_val;
                    }
                }
                in_pos = false;
                lobe_best_val = 0.0;
            }
        }
        if in_pos && lobe_best_lag >= MIN_LAG && lobe_best_lag < MAX_LAG && peak_cnt < MAX_PEAKS {
            peaks[peak_cnt] = (lobe_best_lag as u16, lobe_best_val);
            peak_cnt += 1;
            if lobe_best_val > global_max {
                global_max = lobe_best_val;
            }
        }
        if global_max < 0.45 || peak_cnt == 0 {
            return None;
        }

        let thresh = global_max * 0.85;
        let mut best_lag = 0usize;
        for &(lag_u16, val) in &peaks[..peak_cnt] {
            if val >= thresh {
                best_lag = lag_u16 as usize;
                break;
            }
        }
        if best_lag <= 1 || best_lag >= MAX_LAG {
            return None;
        }

        let ym = nsdf_at(best_lag - 1);
        let y0 = nsdf_at(best_lag);
        let yp = nsdf_at(best_lag + 1);
        let denom = ym - 2.0 * y0 + yp;
        let delta = if denom.abs() > 1e-6 {
            (0.5 * (ym - yp) / denom).clamp(-0.5, 0.5)
        } else {
            0.0
        };
        let period = best_lag as f32 + delta;
        let eff_sr = (sample_rate.max(44_100) as f32) * 0.25;
        let freq = eff_sr / period;
        let a4 = a4_hz.clamp(430, 450) as f32;
        let midi_f = 69.0
            + 12.0 * fast_log2(freq / a4)
            + (flat_semitones.min(4) as f32)
            - (offset_cents.clamp(-50, 50) as f32) * 0.01;
        let midi_round = (midi_f + if midi_f >= 0.0 { 0.5 } else { -0.5 }) as i32;
        let cents = ((midi_f - midi_round as f32) * 100.0).clamp(-50.0, 50.0) as i8;
        let note_idx = midi_round.rem_euclid(12) as u8;
        let octave = (midi_round.div_euclid(12) - 1) as i8;
        Some((freq, note_idx, octave, cents))
    }

    /// Estimates fundamental frequency `(freq_hz, note_idx 0..11, octave, cents)` from the
    /// circular tuner history buffer using 4x-decimated McLeod NSDF + parabolic refinement.
    pub fn detect_tuner_pitch(&self, a4_hz: u16) -> Option<(f32, u8, i8, i8)> {
        let mut dec = [0.0f32; TUNER_DEC4_LEN];
        self.snapshot_tuner_decimated4(&mut dec);
        Self::detect_pitch_decimated4(&dec, self.sample_rate, a4_hz)
    }

    /// Mixes real CC0 acoustic drum patterns (`Virtuosity Drums`) into mono `samples`.
    pub fn mix_drum_block(&mut self, samples: &mut [f32], drum: &DrumState) {
        self.drum_engine.process_mono_block(samples, drum);
    }

    /// Mixes real CC0 acoustic drum patterns (`Virtuosity Drums`) into stereo `left`/`right`.
    pub fn mix_drum_block_stereo(&mut self, left: &mut [f32], right: &mut [f32], drum: &DrumState) {
        self.drum_engine.process_stereo_block(left, right, drum);
    }

    /// Input trim (`-20..+20 dB`, true dB) applied BEFORE the effects chain, so it sets the level
    /// that drives the pedals/NAM/amp instead of acting on the output.
    pub fn apply_input_gain(&mut self, left: &mut [f32], right: &mut [f32], g: &GlobalSettings) {
        let gain = exp10_db(g.input_level_db as f32);
        if (gain - 1.0).abs() < 1e-3 {
            return;
        }
        for s in left.iter_mut().chain(right.iter_mut()) {
            *s *= gain;
        }
    }

    /// Applies global parametric EQ BEFORE the effects chain when `g.eq_enabled && !g.eq_post`.
    pub fn apply_global_pre_eq_stereo(&mut self, left: &mut [f32], right: &mut [f32], g: &GlobalSettings) {
        if !g.eq_enabled {
            if !self.geq_cleared {
                self.geq_l = [BiquadState::zeroed(); 6];
                self.geq_r = [BiquadState::zeroed(); 6];
                self.geq_cleared = true;
            }
            return;
        }
        if g.eq_post {
            return;
        }
        self.geq_cleared = false;
        self.run_global_peq_stereo(left, right, g, true);
    }

    /// Applies global output gain (`80` = 0 dB unity, `0..100` -> mute..+1.9 dB) and post parametric EQ (`GlobalSettings`) in-place on L/R.
    pub fn apply_global_io_stereo(&mut self, left: &mut [f32], right: &mut [f32], g: &GlobalSettings) {
        if !self.skip_output_vol_in_dsp {
            let trim = g.output_vol.min(100) as f32 / 80.0;
            for (l, r) in left.iter_mut().zip(right.iter_mut()) {
                *l *= trim;
                *r *= trim;
            }
        }
        if !g.eq_enabled {
            if !self.geq_cleared {
                self.geq_l = [BiquadState::zeroed(); 6];
                self.geq_r = [BiquadState::zeroed(); 6];
                self.geq_cleared = true;
            }
        } else if g.eq_post {
            self.geq_cleared = false;
            self.run_global_peq_stereo(left, right, g, true);
        }
        let main_out_mode = g.main_out_mode.min(2);
        for (l, r) in left.iter_mut().zip(right.iter_mut()) {
            let mut rl = *l;
            let mut rr = *r;
            if main_out_mode == 1 {
                let m = 0.5 * (rl + rr);
                rl = m;
                rr = m;
            } else if main_out_mode == 2 {
                rr = rl;
            }
            if !rl.is_finite() || rl.abs() >= 1.0 || !rr.is_finite() || rr.abs() >= 1.0 {
                self.output_clip = true;
            }
            *l = if rl.is_finite() { soft_limit(rl) } else { 0.0 };
            *r = if rr.is_finite() { soft_limit(rr) } else { 0.0 };
        }
    }

    /// Applies global output gain and post parametric EQ on a single buffer (`geq_l`).
    pub fn apply_global_io(&mut self, samples: &mut [f32], g: &GlobalSettings) {
        let trim = g.output_vol.min(100) as f32 / 80.0;
        for s in samples.iter_mut() {
            *s *= trim;
        }
        if !g.eq_enabled {
            self.geq_l = [BiquadState::zeroed(); 6];
            self.geq_r = [BiquadState::zeroed(); 6];
        } else if g.eq_post {
            let mut dummy = [0.0f32; 64];
            for chunk in samples.chunks_mut(64) {
                let n = chunk.len();
                self.run_global_peq_stereo(chunk, &mut dummy[..n], g, false);
            }
        }
        for s in samples.iter_mut() {
            let r = *s;
            if !r.is_finite() || r.abs() >= 1.0 {
                self.output_clip = true;
            }
            *s = if r.is_finite() { soft_limit(r) } else { 0.0 };
        }
    }

    fn run_global_peq_stereo(
        &mut self,
        left: &mut [f32],
        right: &mut [f32],
        g: &GlobalSettings,
        stereo_r: bool,
    ) {
        let sr_u = self.sample_rate.max(44_100);
        let key = [
            g.eq_low_cut_hz as u32,
            g.eq_high_cut_hz as u32,
            g.eq_band_types as u32,
            g.eq_bands[0].freq_hz as u32,
            (g.eq_bands[0].gain_db10 as i32) as u32,
            g.eq_bands[0].q_x10 as u32,
            g.eq_bands[1].freq_hz as u32,
            (g.eq_bands[1].gain_db10 as i32) as u32,
            g.eq_bands[1].q_x10 as u32,
            g.eq_bands[2].freq_hz as u32,
            (g.eq_bands[2].gain_db10 as i32) as u32,
            g.eq_bands[2].q_x10 as u32,
            g.eq_bands[3].freq_hz as u32,
            (g.eq_bands[3].gain_db10 as i32) as u32,
            g.eq_bands[3].q_x10 as u32,
            sr_u,
        ];
        if self.geq_cached_key != key {
            let (coeffs, mask) = global_peq_coeffs(g, sr_u as f32);
            self.geq_cached_coeffs = coeffs;
            self.geq_cached_mask = mask;
            self.geq_cached_key = key;
        }
        let mask = self.geq_cached_mask;
        if mask == 0 {
            if !self.geq_cleared {
                self.geq_l = [BiquadState::zeroed(); 6];
                if stereo_r {
                    self.geq_r = [BiquadState::zeroed(); 6];
                }
                self.geq_cleared = true;
            }
            return;
        }
        let coeffs = self.geq_cached_coeffs;
        let apply_ch = |buf: &mut [f32], st: &mut [BiquadState; 6]| {
            for stage in 0..6 {
                if (mask & (1u8 << stage)) != 0 {
                    st[stage].process_block(buf, coeffs[stage]);
                }
            }
        };
        apply_ch(left, &mut self.geq_l);
        if stereo_r {
            apply_ch(right, &mut self.geq_r);
        }
    }

    /// Updates `output_peak` and `output_clip` from the pre-drum guitar/FX output block.
    #[cfg_attr(target_os = "none", unsafe(link_section = ".text.itcm_dsp"))]
    pub fn record_final_output_peak(&mut self, left: &[f32], right: &[f32]) {
        let mut pk = 0.0f32;
        let mut non_finite = false;
        for &s in left.iter().chain(right.iter()) {
            if !s.is_finite() {
                non_finite = true;
                continue;
            }
            let a = s.abs();
            if a > pk {
                pk = a;
            }
        }
        let prev_out = sanitize_meter_peak(self.output_peak);
        self.output_peak = sanitize_meter_peak(pk).max(prev_out * 0.97);
        if pk >= 0.9995 || non_finite {
            self.output_clip = true;
        }
    }
}

/// Energy-normalizes an IR, then caps its worst-case magnitude response at about +3 dB so that
/// bass-heavy or resonant IRs can never push a normal guitar signal into clipping.
fn ir_scale(n: usize, tap: impl Fn(usize) -> f32) -> f32 {
    let mut energy = 0.0f32;
    for i in 0..n {
        let v = tap(i);
        energy += v * v;
    }
    let mut scale = if energy > 1e-9 { 1.0 / sqrt_f32(energy) } else { 1.0 };
    let mut peak = 0.0f32;
    for k in 0..40 {
        // 60 Hz .. ~12 kHz (normalized to a 48 kHz grid), log spaced.
        let f = 60.0 * (200.0f32).powf_approx(k as f32 / 39.0) / 48_000.0;
        let (mut re, mut im) = (0.0f32, 0.0f32);
        for i in 0..n {
            let ph = (f * i as f32) % 1.0;
            let t = tap(i);
            re += t * fast_sin((ph + 0.25) % 1.0);
            im += t * fast_sin(ph);
        }
        let m = sqrt_f32(re * re + im * im);
        if m > peak {
            peak = m;
        }
    }
    peak *= scale;
    if peak > 1.4 {
        scale *= 1.4 / peak;
    }
    scale
}

trait PowfApprox {
    fn powf_approx(self, e: f32) -> f32;
}
impl PowfApprox for f32 {
    /// `self^e` for `self > 0` via exp2/log2 (no libm in `no_std`).
    fn powf_approx(self, e: f32) -> f32 {
        let l = fast_log2(self) * e;
        let i = l.max(0.0) as i32 as f32; // exponent is always >= 0 here
        let f = l.max(0.0) - i;
        // 2^f on [0,1) minimax polynomial
        let p = 1.0 + f * (LN_2 + f * (0.240_226_5 + f * (0.055_504_1 + f * 0.009_618_1)));
        let bits = (((i as i32) + 127) as u32) << 23;
        f32::from_bits(bits) * p
    }
}

/// One-channel model voicing. `st` = 5 persistent filter/envelope states for this slot+channel.
#[cfg_attr(target_os = "none", unsafe(link_section = ".text.itcm_dsp"))]
#[inline(always)]
fn dc_block_st(st: &mut [f32; 8], x: f32) -> f32 {
    let y = x - st[6] + 0.9985 * st[7];
    st[6] = x;
    st[7] = y;
    y
}

#[inline(always)]
fn trem_wave_01(ph: f32, wave: usize) -> f32 {
    let p = ph - (ph as i32) as f32;
    let p = if p < 0.0 { p + 1.0 } else { p };
    match wave {
        1 => {
            // Triangle 0..1
            if p < 0.5 { p * 2.0 } else { 2.0 - p * 2.0 }
        }
        2 => {
            // Soft-edged Square 0..1 (prevents clicky aliasing)
            let s = fast_sin(p);
            0.5 + 0.5 * fast_tanh(s * 5.5)
        }
        _ => 0.5 + 0.5 * fast_sin(p),
    }
}

/// DST output level taper: `0` = silence, `50` = `0 dB` unity (`1.0x`), `100` = `+max_boost_db` output boost.
#[inline(always)]
fn dst_level_gain(k2: f32, max_boost_db: f32) -> f32 {
    if k2 <= 0.001 {
        0.0
    } else if k2 <= 0.5 {
        let t = k2 * 2.0;
        t * t * (0.45 + 0.55 * t)
    } else {
        exp10_db((k2 - 0.5) * 2.0 * max_boost_db)
    }
}

#[derive(Clone, Copy)]
struct DstBlockCoeffs {
    sw3: usize,
    sw4: usize,
    a0: f32,
    a1: f32,
    a2: f32,
    gain: f32,
    extra: f32,
    inv_pos: f32,
    pos2: f32,
    inv_neg: f32,
    neg2: f32,
    bias_tanh: f32,
}

impl DstBlockCoeffs {
    #[inline]
    fn prepare(m: usize, k0: f32, k1: f32, p: &[f32], sr2: f32) -> Self {
        let sw3 = if p[3].is_finite() { (p[3].clamp(0.0, 2.0) + 0.5) as usize } else { 0 };
        let sw4 = if p[4].is_finite() { (p[4].clamp(0.0, 2.0) + 0.5) as usize } else { 0 };
        let mut c = Self {
            sw3,
            sw4,
            a0: 0.0,
            a1: 0.0,
            a2: 0.0,
            gain: 1.0,
            extra: 0.0,
            inv_pos: 1.0,
            pos2: 1.0,
            inv_neg: 1.0,
            neg2: 1.0,
            bias_tanh: 0.0,
        };
        match m {
            1 => {
                // Alley Rodent: op-amp slew limiter softens naturally as Gain increases
                let ruetz = sw4 != 0;
                c.a0 = one_pole_hz_coeff(16_000.0, sr2);
                c.a1 = one_pole_hz_coeff(if ruetz { 140.0 } else { 1540.0 }, sr2);
                c.a2 = one_pole_hz_coeff(60.5, sr2);
                c.gain = if ruetz { 2.5 + k0 * 28.0 } else { 4.0 + k0 * 95.0 };
                c.extra = (0.38 - 0.24 * k0).clamp(0.11, 0.38);
            }
            2 => {
                // Yellow Super OD-1: 720.5 Hz shunt + 3-diode asym soft-clipper
                c.a0 = one_pole_hz_coeff(if sw4 != 0 { 440.0 } else { 720.5 }, sr2);
                c.gain = 2.6 + k0 * 36.0;
                c.a1 = one_pole_hz_coeff(if sw4 != 0 { 6800.0 } else { 3200.0 }, sr2);
            }
            3 => {
                let in_hp_hz = match sw4 {
                    1 => 45.0,
                    2 => 185.0,
                    _ => 110.0,
                };
                c.a0 = one_pole_hz_coeff(in_hp_hz, sr2);
                c.gain = match sw4 {
                    1 => 4.8 + k0 * 48.0,
                    2 => 6.8 + k0 * 66.0,
                    _ => 6.0 + k0 * 58.0,
                };
                c.a1 = one_pole_hz_coeff(3200.0, sr2);
            }
            4 => {
                // Golden Mythos OD: dual-gang clean-blend (100% clean @ Gain=0, crossfading into Ge/Si clip)
                c.a0 = one_pole_hz_coeff(106.0, sr2);
                c.a1 = one_pole_hz_coeff(980.0, sr2);
                c.extra = 1.0 - 0.85 * k0;
                let cap = if sw3 == 0 { 0.45 } else { 0.95 };
                let cap2 = cap * 0.92;
                c.inv_pos = 1.0 / cap;
                c.pos2 = cap * cap;
                c.inv_neg = 1.0 / cap2;
                c.neg2 = cap2 * cap2;
                c.gain = 2.0 + k0 * 32.0;
                c.bias_tanh = k0 * (0.35 + 0.75 * k0);
            }
            5 => {
                let si = sw3 != 0;
                let bias = (k1 - 0.5) * 0.75 + if si { 0.12 } else { 0.34 };
                c.extra = bias;
                c.gain = if si { 6.0 + k0 * 105.0 } else { 4.2 + k0 * 75.0 };
                c.bias_tanh = fast_tanh(bias * 0.8);
                c.a0 = one_pole_hz_coeff(if si { 7200.0 } else { 3600.0 }, sr2);
            }
            6 => {
                c.a0 = one_pole_hz_coeff(if sw3 == 2 { 160.0 } else { 320.0 }, sr2);
                c.gain = 7.0 + k0 * 120.0;
            }
            7 => {
                c.gain = 9.5 + k0 * 155.0;
            }
            8 => {
                c.a0 = one_pole_hz_coeff(if sw4 == 2 { 420.0 } else { 140.0 }, sr2);
                c.gain = 1.4 + k0 * 22.0;
            }
            9 => {
                let hp_mode = sw3 != 0;
                c.a0 = one_pole_hz_coeff(235.0, sr2);
                c.a1 = one_pole_hz_coeff(7200.0, sr2);
                c.gain = (2.2 + k0 * 44.0) * if hp_mode { 1.35 } else { 1.0 };
                if hp_mode {
                    c.a2 = one_pole_hz_coeff(1400.0, sr2);
                }
            }
            10 => {
                // Green Skreamer 808: 720.5 Hz (4.7k/47nF) or Fat 338.6 Hz (100nF) shunt
                c.a0 = one_pole_hz_coeff(if sw4 != 0 { 338.6 } else { 720.5 }, sr2);
                c.gain = 2.6 + k0 * 36.0;
                c.a1 = one_pole_hz_coeff(2800.0, sr2);
            }
            11 => {
                let hard = sw4 != 0;
                c.gain = 1.6 + k0 * if hard { 26.0 } else { 15.0 };
                let cap = if hard { 0.65 } else { 1.15 };
                let cap2 = cap * 0.92;
                c.inv_pos = 1.0 / cap;
                c.pos2 = cap * cap;
                c.inv_neg = 1.0 / cap2;
                c.neg2 = cap2 * cap2;
                if sw3 != 0 {
                    c.a0 = one_pole_hz_coeff(3800.0, sr2);
                }
            }
            12 => {
                let red = sw3 != 0;
                c.gain = (1.8 + k0 * 20.0) * if red { 2.4 } else { 1.0 };
                if sw4 != 0 {
                    c.a0 = one_pole_hz_coeff(3400.0, sr2);
                }
            }
            _ => {
                // Green Skreamer 9: 720.5 Hz (4.7k/47nF) or Fat 338.6 Hz (100nF) shunt
                c.a0 = one_pole_hz_coeff(if sw4 != 0 { 338.6 } else { 720.5 }, sr2);
                c.gain = 2.6 + k0 * 36.0;
            }
        }
        c
    }
}

#[inline(never)]
fn dst_waveshape(
    m: usize,
    x: f32,
    c: &DstBlockCoeffs,
    hp_lp: &mut f32,
    aux: &mut DstAuxCh,
) -> f32 {
    let sw3 = c.sw3;
    let sw4 = c.sw4;
    match m {
        1 => {
            // Dirty Rodent: 7.2 Hz HPF + 1k/1nF LPF -> slew limiter -> dual feedback HPFs
            // (1.54 kHz & 60.5 Hz; Ruetz lifts 47R leg) -> Vintage Si / Turbo LED / Dirty Ge
            let ruetz = sw4 != 0;
            aux.f1 = flush_denorm(aux.f1 + c.a0 * (x - aux.f1));
            aux.slew = flush_denorm(aux.slew + (aux.f1 - aux.slew).clamp(-c.extra, c.extra));
            *hp_lp = flush_denorm(*hp_lp + c.a1 * (aux.slew - *hp_lp));
            aux.f2 = flush_denorm(aux.f2 + c.a2 * (aux.slew - aux.f2));
            let driven = (aux.slew - *hp_lp * if ruetz { 0.25 } else { 0.65 }) * c.gain + (aux.slew - aux.f2) * 1.4;
            match sw3 {
                1 => adaa1_asym_precomp(driven, 1.0 / 1.55, 1.55 * 1.55, 1.0 / 1.55, 1.55 * 1.55, &mut aux.adaa_u, &mut aux.adaa_f1) * 0.85,
                2 => adaa1_asym_precomp(driven * 1.35, 1.0 / 0.52, 0.52 * 0.52, 1.0 / 0.44, 0.44 * 0.44, &mut aux.adaa_u, &mut aux.adaa_f1) * 1.35,
                _ => adaa1_asym_precomp(driven, 1.0 / 0.85, 0.85 * 0.85, 1.0 / 0.85, 0.85 * 0.85, &mut aux.adaa_u, &mut aux.adaa_f1) * 1.05,
            }
        }
        2 => {
            // Yellow Asym OD: non-inverting 720.5 Hz bass shunt + 3-diode asymmetric soft-clipper
            *hp_lp = flush_denorm(*hp_lp + c.a0 * (x - *hp_lp));
            let hp = x - *hp_lp;
            let v = hp * c.gain;
            let clipped = if sw3 == 0 {
                adaa1_asym_precomp(v, 1.0 / 1.85, 1.85 * 1.85, 1.0 / 1.05, 1.05 * 1.05, &mut aux.adaa_u, &mut aux.adaa_f1)
            } else {
                adaa1_asym_precomp(v, 1.0 / 1.65, 1.65 * 1.65, 1.0 / 1.65, 1.65 * 1.65, &mut aux.adaa_u, &mut aux.adaa_f1)
            };
            aux.f1 = flush_denorm(aux.f1 + c.a1 * (clipped - aux.f1));
            *hp_lp * 0.55 + aux.f1 * 0.62
        }
        3 => {
            // Crimson Pi Fuzz: input boost + 2 cascaded 1N914+470pF feedback clippers; Voicing City/Siberian/Horned
            *hp_lp = flush_denorm(*hp_lp + c.a0 * (x - *hp_lp));
            let s0 = x - *hp_lp;
            let c1 = adaa1_softclip(s0 * c.gain, &mut aux.adaa_u, &mut aux.adaa_f1);
            aux.f1 = flush_denorm(aux.f1 + c.a1 * (c1 - aux.f1));
            adaa1_softclip(aux.f1 * 3.6, &mut aux.adaa2_u, &mut aux.adaa2_f1) * 0.92
        }
        4 => {
            // Gold Mythos OD: dual-gang clean-blend (0% fuzz @ Gain=0) + 1N34A Ge / Si clip + Fat switch
            *hp_lp = flush_denorm(*hp_lp + c.a1 * (x - *hp_lp));
            aux.f1 = flush_denorm(aux.f1 + c.a0 * (x - aux.f1));
            let mid_push = (x - *hp_lp) * 0.45;
            let fat_bass = if sw4 != 0 { aux.f1 * 0.45 } else { 0.0 };
            let clean_path = x * c.extra + (x - *hp_lp) * (0.18 * c.extra);
            let driven = if c.bias_tanh > 1e-4 {
                adaa1_asym_precomp((x + mid_push) * c.gain, c.inv_pos, c.pos2, c.inv_neg, c.neg2, &mut aux.adaa_u, &mut aux.adaa_f1)
                    * c.bias_tanh
            } else {
                0.0
            };
            clean_path + fat_bass + driven
        }
        5 => {
            // Smiley Fuzz: Ge NKT275 (warm asym + 3.8 kHz rolloff) vs Si BC108 (higher gain, brighter) + Cleanup + Bias
            let si = sw3 != 0;
            let cleanup = sw4 != 0;
            let env_in = if cleanup {
                aux.f2 = flush_denorm(aux.f2 + 0.002 * (x.abs() - aux.f2));
                (0.45 + aux.f2 * 2.8).min(1.0)
            } else {
                1.0
            };
            let g = c.gain * env_in;
            let y = if si {
                adaa1_asym_precomp(x * g + c.extra, 1.0 / 0.95, 0.95 * 0.95, 1.0 / 0.90, 0.90 * 0.90, &mut aux.adaa_u, &mut aux.adaa_f1)
            } else {
                adaa1_asym_precomp(x * g + c.extra, 1.0 / 0.78, 0.78 * 0.78, 1.0 / 0.55, 0.55 * 0.55, &mut aux.adaa_u, &mut aux.adaa_f1)
            } - c.bias_tanh;
            aux.f1 = flush_denorm(aux.f1 + c.a0 * (y - aux.f1));
            aux.f1
        }
        6 => {
            // Citrus Classic Dist: Stock (sym Si) / BrightLED (asym LED+Si, +mids) / DualLED (dual LED, thicker)
            *hp_lp = flush_denorm(*hp_lp + c.a0 * (x - *hp_lp));
            let v = (x - *hp_lp * if sw3 == 2 { 0.55 } else { 0.85 }) * c.gain;
            match sw3 {
                1 => adaa1_asym_precomp(v, 1.0 / 1.35, 1.35 * 1.35, 1.0 / 0.72, 0.72 * 0.72, &mut aux.adaa_u, &mut aux.adaa_f1) * 1.05,
                2 => adaa1_asym_precomp(v * 0.85, 1.0 / 1.55, 1.55 * 1.55, 1.0 / 1.45, 1.45 * 1.45, &mut aux.adaa_u, &mut aux.adaa_f1) * 1.15,
                _ => adaa1_asym_precomp(v, 1.0 / 0.82, 0.82 * 0.82, 1.0 / 0.82, 0.82 * 0.82, &mut aux.adaa_u, &mut aux.adaa_f1) * 1.0,
            }
        }
        7 => {
            // Black Metal Engine: dual-stage high-gain ADAA1
            let a = adaa1_softclip(x * c.gain, &mut aux.adaa_u, &mut aux.adaa_f1);
            adaa1_softclip(a * 4.0, &mut aux.adaa2_u, &mut aux.adaa2_f1) * 0.95
        }
        8 => {
            // Preamp Box OD: Comp mode 0=Std, 1=Open (2x headroom), 2=Tight (pre-HPF + tighter asym)
            *hp_lp = flush_denorm(*hp_lp + c.a0 * (x - *hp_lp));
            let s = if sw4 == 2 { x - *hp_lp * 0.75 } else { x };
            let v = s * c.gain;
            match sw4 {
                1 => adaa1_asym_precomp(v, 1.0 / 1.85, 1.85 * 1.85, 1.0 / 1.75, 1.75 * 1.75, &mut aux.adaa_u, &mut aux.adaa_f1) * 0.90,
                2 => adaa1_asym_precomp(v, 1.0 / 0.72, 0.72 * 0.72, 1.0 / 0.58, 0.58 * 0.58, &mut aux.adaa_u, &mut aux.adaa_f1) * 0.90,
                _ => adaa1_asym_precomp(v, 1.0 / 1.05, 1.05 * 1.05, 1.0 / 0.92, 0.92 * 0.92, &mut aux.adaa_u, &mut aux.adaa_f1) * 0.90,
            }
        }
        9 => {
            // Obsidian Drive: 7.2 Hz HPF -> TL082 (68nF bass shelf + 220pF HF rolloff, 9V vs 18V rail)
            // -> asym 2N7000 + 1N34A MOSFET clip -> Peak LP (33k) vs HP (13.2k) boost & upper-mid peak
            let v18 = sw4 != 0;
            let hp_mode = sw3 != 0;
            *hp_lp = flush_denorm(*hp_lp + c.a0 * (x - *hp_lp));
            let pre = x - *hp_lp * 0.42;
            aux.f1 = flush_denorm(aux.f1 + c.a1 * (pre - aux.f1));
            let clipped = if v18 {
                adaa1_asym_precomp(aux.f1 * c.gain, 1.0 / 1.55, 1.55 * 1.55, 1.0 / 1.18, 1.18 * 1.18, &mut aux.adaa_u, &mut aux.adaa_f1)
            } else {
                adaa1_asym_precomp(aux.f1 * c.gain, 1.0 / 0.85, 0.85 * 0.85, 1.0 / 0.64, 0.64 * 0.64, &mut aux.adaa_u, &mut aux.adaa_f1)
            };
            if hp_mode {
                aux.f2 = flush_denorm(aux.f2 + c.a2 * (clipped - aux.f2));
                (clipped + (clipped - aux.f2) * 0.42) * 1.18
            } else {
                clipped * 0.92
            }
        }
        10 => {
            // Green Skreamer 808: non-inverting 720.5 Hz shunt -> 2x OS soft-clipper + warm op-amp feedback sum
            *hp_lp = flush_denorm(*hp_lp + c.a0 * (x - *hp_lp));
            let hp = x - *hp_lp;
            let v = hp * c.gain;
            let clipped = if sw3 != 0 {
                adaa1_asym_precomp(v, 1.0 / 1.75, 1.75 * 1.75, 1.0 / 1.25, 1.25 * 1.25, &mut aux.adaa_u, &mut aux.adaa_f1)
            } else {
                adaa1_asym_precomp(v, 1.0 / 1.65, 1.65 * 1.65, 1.0 / 1.65, 1.65 * 1.65, &mut aux.adaa_u, &mut aux.adaa_f1)
            };
            aux.f1 = flush_denorm(aux.f1 + c.a1 * (clipped - aux.f1));
            *hp_lp * 0.55 + (aux.f1 * 0.58 + clipped * 0.42) * 0.62
        }
        11 => {
            // Blue Circuitry OD: transparent 2x2 1N4148 clip, sw3=High Cut, sw4=Hard Clip
            let y = adaa1_asym_precomp(x * c.gain, c.inv_pos, c.pos2, c.inv_neg, c.neg2, &mut aux.adaa_u, &mut aux.adaa_f1);
            if sw3 != 0 {
                aux.f1 = flush_denorm(aux.f1 + c.a0 * (y - aux.f1));
                aux.f1 * 0.85
            } else {
                y * 0.85
            }
        }
        12 => {
            // Golden Dawn OD: sw3=0 Blue (open) / 1 Red (+9 dB denser), sw4=Hi Cut (3.6 kHz)
            let red = sw3 != 0;
            let y = if red {
                adaa1_asym_precomp(x * c.gain, 1.0 / 0.72, 0.72 * 0.72, 1.0 / 0.56, 0.56 * 0.56, &mut aux.adaa_u, &mut aux.adaa_f1)
            } else {
                adaa1_asym_precomp(x * c.gain, 1.0 / 1.12, 1.12 * 1.12, 1.0 / 1.02, 1.02 * 1.02, &mut aux.adaa_u, &mut aux.adaa_f1)
            };
            let mix_out = if red { y * 0.85 + x * 0.25 } else { y * 0.65 + x * 0.52 };
            if sw4 != 0 {
                aux.f1 = flush_denorm(aux.f1 + c.a0 * (mix_out - aux.f1));
                aux.f1
            } else {
                mix_out
            }
        }
        _ => {
            // Green Skreamer 9: non-inverting 720.5 Hz shunt -> 2x OS soft-clipper + crisp op-amp feedback sum
            *hp_lp = flush_denorm(*hp_lp + c.a0 * (x - *hp_lp));
            let hp = x - *hp_lp;
            let v = hp * c.gain;
            let clipped = if sw3 != 0 {
                adaa1_asym_precomp(v, 1.0 / 1.75, 1.75 * 1.75, 1.0 / 1.25, 1.25 * 1.25, &mut aux.adaa_u, &mut aux.adaa_f1)
            } else {
                adaa1_asym_precomp(v, 1.0 / 1.65, 1.65 * 1.65, 1.0 / 1.65, 1.65 * 1.65, &mut aux.adaa_u, &mut aux.adaa_f1)
            };
            *hp_lp * 0.55 + clipped * 0.62
        }
    }
}

/// ITCM-resident register-cached 2x oversampled `Green Skreamer 9` (`m == 0`) fast path.
#[cfg_attr(target_os = "none", unsafe(link_section = ".text.itcm_dsp"))]
#[inline(never)]
fn dst_skreamer_block(
    ch: &mut [f32],
    c: &DstBlockCoeffs,
    gyr_bq: &[f32; 5],
    gyr_lp_a: f32,
    vol: f32,
    st: &mut [f32; 8],
    aux: &mut DstAuxCh,
) {
    let a0 = c.a0;
    let gain = c.gain;
    let asym = c.sw3 != 0;
    let (inv_p, p2, inv_n, n2) = if asym {
        (1.0 / 1.75, 1.75 * 1.75, 1.0 / 1.25, 1.25 * 1.25)
    } else {
        (1.0 / 1.65, 1.65 * 1.65, 1.0 / 1.65, 1.65 * 1.65)
    };
    let (b0, b1, b2, neg_a1, neg_a2) = (gyr_bq[0], gyr_bq[1], gyr_bq[2], -gyr_bq[3], -gyr_bq[4]);
    let mut hp_lp = st[1];
    let mut lp_tone = st[2];
    let mut prev_x = st[5];
    let mut dc_x = st[6];
    let mut dc_y = st[7];
    let mut adaa_u = aux.adaa_u;
    let mut adaa_f1 = aux.adaa_f1;
    let mut z1 = aux.bq0.z1;
    let mut z2 = aux.bq0.z2;

    for s in ch.iter_mut() {
        let x = *s;
        let mid = 0.5 * (prev_x + x);
        prev_x = x;

        hp_lp = flush_denorm(hp_lp + a0 * (mid - hp_lp));
        let cl0 = adaa1_asym_precomp((mid - hp_lp) * gain, inv_p, p2, inv_n, n2, &mut adaa_u, &mut adaa_f1);
        let y0 = hp_lp * 0.55 + cl0 * 0.62;

        hp_lp = flush_denorm(hp_lp + a0 * (x - hp_lp));
        let cl1 = adaa1_asym_precomp((x - hp_lp) * gain, inv_p, p2, inv_n, n2, &mut adaa_u, &mut adaa_f1);
        let y1 = hp_lp * 0.55 + cl1 * 0.62;

        let xdc = 0.5 * (y0 + y1);
        let y = xdc - dc_x + 0.9985 * dc_y;
        dc_x = xdc;
        dc_y = y;

        let y_pk = fma_f32(b0, y, z1);
        z1 = flush_denorm(fma_f32(b1, y, fma_f32(neg_a1, y_pk, z2)));
        z2 = flush_denorm(fma_f32(b2, y, neg_a2 * y_pk));

        lp_tone = flush_denorm(lp_tone + gyr_lp_a * (y_pk - lp_tone));
        let raw_out = lp_tone * vol;
        let a = raw_out.abs();
        *s = if a <= 1.80 {
            raw_out
        } else {
            let lim = 1.80 + 0.80 * fast_tanh((a - 1.80) / 0.80);
            if raw_out < 0.0 { -lim } else { lim }
        };
    }

    st[1] = hp_lp;
    st[2] = lp_tone;
    st[5] = prev_x;
    st[6] = dc_x;
    st[7] = dc_y;
    aux.adaa_u = adaa_u;
    aux.adaa_f1 = adaa_f1;
    aux.bq0.z1 = z1;
    aux.bq0.z2 = z2;
}

/// One-channel model voicing. `st` = 8 persistent filter/envelope/OS/DC states + `aux` for ADAA1/EQ.
#[allow(clippy::too_many_arguments)]
#[inline(never)]
fn voice_ch(
    cat: usize,
    model: usize,
    sr: f32,
    p: &[f32],
    st: &mut [f32; 8],
    aux: &mut DstAuxCh,
    wah_s: &mut f32,
    ch: &mut [f32],
) {
    let k0 = norm_0_100(p[0]);
    let k1 = norm_0_100(p[1]);
    let k2 = norm_0_100(p[2]);
    match (cat, model) {
        // ---------------- PRE (Drive/Boosts; model 0 Comp uses run_comp_stereo) ----------------
        (0, 1) => {
            // Clean Boost: discrete class-A headroom (+24 dB @ Level=100), p[2]=Voice (Flat/Warm/Mid-Treble), p[3]=9V/18V
            let voice = if p[2].is_finite() { (p[2].clamp(0.0, 2.0) + 0.5) as usize } else { 0 };
            let v18 = p[3].is_finite() && p[3] >= 0.5;
            let g = db_to_gain(k0 * 12.0) * dst_level_gain(k1, 24.0);
            let cap = if v18 { 3.5 } else { 2.2 };
            let a_mid = one_pole_hz_coeff(1200.0, sr);
            let a_warm = one_pole_hz_coeff(3200.0, sr);
            for s in ch.iter_mut() {
                let mut x = *s * g;
                if voice == 1 {
                    aux.f1 = flush_denorm(aux.f1 + a_warm * (x - aux.f1));
                    x = aux.f1 + 0.06 * x * x / (1.0 + x.abs());
                } else if voice == 2 {
                    aux.f1 = flush_denorm(aux.f1 + a_mid * (x - aux.f1));
                    x += (x - aux.f1) * 0.55;
                }
                *s = adaa1_asym(x, cap, cap * if voice == 1 { 0.90 } else { 1.0 }, &mut aux.adaa_u, &mut aux.adaa_f1);
            }
        }
        (0, 2) => {
            // Vintage Treble Boost: p[2]=Range (0=4.7nF 1350Hz, 1=10nF 635Hz, 2=47nF 135Hz), p[3]=Ge(0)/Si(1)
            let range = if p[2].is_finite() { (p[2].clamp(0.0, 2.0) + 0.5) as usize } else { 0 };
            let si = p[3].is_finite() && p[3] >= 0.5;
            let hp_hz = match range { 1 => 635.0, 2 => 135.0, _ => 1350.0 };
            let g = (1.6 + k0 * 8.5) * if si { 1.35 } else { 1.0 };
            let lvl = dst_level_gain(k1, 20.0);
            let hpc = one_pole_hz_coeff(hp_hz, sr);
            let lp_c = one_pole_hz_coeff(if si { 9500.0 } else { 4400.0 }, sr);
            let bias = if si { 0.02 } else { 0.14 };
            let bias0 = fast_tanh(bias);
            for s in ch.iter_mut() {
                st[1] = flush_denorm(st[1] + hpc * (*s - st[1]));
                let hp = *s - st[1];
                let u = (hp * 1.45 + *s * 0.22) * g + bias;
                let driven = adaa1_asym(u, if si { 0.95 } else { 0.78 }, if si { 0.95 } else { 0.58 }, &mut aux.adaa_u, &mut aux.adaa_f1) - bias0;
                aux.f1 = flush_denorm(aux.f1 + lp_c * (driven - aux.f1));
                *s = dc_block_st(st, aux.f1) * lvl;
            }
        }
        (0, _) => {
            // Octave-up fuzz: p[2]=0 Oct+Fuzz / 1 Fuzz Only, p[3]=0 Vintage / 1 Scoop
            let oct_on = !p[2].is_finite() || p[2] < 0.5;
            let scoop = p[3].is_finite() && p[3] >= 0.5;
            let g = 2.0 + k0 * 12.0;
            let lvl = 0.3 + k1 * 0.7;
            let lp_c = one_pole_hz_coeff(4500.0, sr);
            let sc_c = one_pole_hz_coeff(750.0, sr);
            for s in ch.iter_mut() {
                let x = *s;
                let mid = 0.5 * (st[5] + x);
                st[5] = x;
                let raw_in = if oct_on {
                    let rect = 0.5 * (mid.abs() + x.abs());
                    st[1] = flush_denorm(st[1] + lp_c * (rect - st[1]));
                    dc_block_st(st, st[1]) * 1.4 + x * 0.4
                } else {
                    x * 1.35
                };
                let mut fz = adaa1_softclip(raw_in * g, &mut aux.adaa_u, &mut aux.adaa_f1);
                if scoop {
                    aux.f1 = flush_denorm(aux.f1 + sc_c * (fz - aux.f1));
                    fz = aux.f1 * 0.65 + (fz - aux.f1) * 1.25;
                }
                *s = fz * lvl;
            }
        }
        // ---------------- WAH ----------------
        (1, m) => {
            let vol = 0.5 + k2;
            let voice = if p[3].is_finite() { (p[3].clamp(0.0, 2.0) + 0.5) as usize } else { 0 };
            let (f_lo_hz, f_hi_hz, q_scale) = if m == 2 {
                (260.0f32, 2600.0f32, 0.85f32)
            } else {
                let (bl, bh, bq) = match m {
                    1 => (340.0f32, 1900.0f32, 0.72f32), // Euro Classic
                    _ => (380.0f32, 2100.0f32, 1.0f32),  // Inductor Cry Wah
                };
                match voice {
                    1 => (bl * 1.10, bh * 1.12, bq * 0.85), // Yellow Inductor
                    2 => (bl * 0.78, bh * 0.86, bq * 0.72), // Wide Sweep
                    _ => (bl, bh, bq),                      // Red Inductor
                }
            };
            let q_base = ((0.55 - k1 * 0.4) * q_scale).clamp(0.08, 0.7);
            let auto_decay_ms = if m == 2 && p[3].is_finite() && p[3] >= 5.0 {
                p[3].clamp(10.0, 500.0)
            } else {
                120.0
            };
            let auto_rel_c = one_pole_ms_coeff(auto_decay_ms, sr);
            let auto_down = m == 2 && p[4].is_finite() && p[4] >= 0.5;
            let auto_mode = if m == 2 && p[5].is_finite() { (p[5].clamp(0.0, 2.0) + 0.5) as usize } else { 0 };
            if m != 2 && *wah_s < 0.0 {
                *wah_s = k0;
            }
            for s in ch.iter_mut() {
                let pos = if m == 2 {
                    let a = s.abs();
                    st[0] = flush_denorm(st[0] + if a > st[0] { 0.02 } else { auto_rel_c } * (a - st[0]));
                    let env_pos = (st[0] * (2.0 + k0 * 18.0)).min(1.0);
                    if auto_down { 1.0 - env_pos } else { env_pos }
                } else {
                    *wah_s = flush_denorm(*wah_s + 0.04 * (k0 - *wah_s));
                    *wah_s
                };
                let freq = f_lo_hz + pos * (f_hi_hz - f_lo_hz);
                let f = (TAU * freq / sr).clamp(0.03, 0.45);
                let q_eff = (q_base * (1.12 - 0.32 * pos)).clamp(0.08, 0.72);
                let xin = if m != 2 { fast_tanh(*s * 1.2) * 0.86 } else { *s };
                let hp = xin - st[3] - q_eff * st[4];
                st[4] = flush_denorm(st[4] + f * hp);
                st[3] = flush_denorm(st[3] + f * st[4]);
                let tap = match auto_mode {
                    1 => st[3], // LP
                    2 => hp,    // HP
                    _ => st[4], // BP
                };
                *s = (tap * 0.75 + *s * 0.25) * vol;
            }
        }
        // ---------------- DST ----------------
        (2, m) => {
            let max_boost_db = match m {
                4 => 22.0,
                0 | 10 => 20.0,
                _ => 18.0,
            };
            let vol = dst_level_gain(k2, max_boost_db);
            let tone = k1;
            let sr2 = sr * 2.0;
            let sw3 = if p[3].is_finite() { (p[3].clamp(0.0, 2.0) + 0.5) as usize } else { 0 };
            let tone_key = ((m as u64) << 56)
                | ((tone.to_bits() as u64) << 24)
                | ((sr as u64) << 8)
                | (if m == 7 {
                    (p[3].to_bits().rotate_left(3) ^ p[4].to_bits().rotate_left(7) ^ p[5].to_bits()) as u64 & 0xFF
                } else if m == 8 {
                    p[3].to_bits() as u64 & 0xFF
                } else {
                    0
                });
            let (met_lo_c, met_mid_c, pb_lo_c, gyr_bq, gyr_lp_a, rod_a, gen_lp_a) = if aux.tone_key == tone_key {
                (aux.tone_bq0, aux.tone_bq1, aux.tone_bq0, aux.tone_bq0, aux.tone_a0, aux.tone_a0, aux.tone_a0)
            } else {
                let mut bq0 = [1.0f32, 0.0, 0.0, 0.0, 0.0];
                let mut bq1 = [1.0f32, 0.0, 0.0, 0.0, 0.0];
                let mut a0_t = 0.0f32;
                if matches!(m, 0 | 2 | 10) {
                    let (max_hz, peak_hz, peak_db) = if tone < 0.5 {
                        (720.0 + tone * 2.0 * 1480.0, 1100.0, tone * 2.0 * 1.5)
                    } else {
                        let top = if m == 10 { 3000.0 } else { 4200.0 };
                        let hi_pk = if m == 10 { 2400.0 } else { 3100.0 };
                        (
                            2200.0 + (tone - 0.5) * 2.0 * (top - 2200.0),
                            1200.0 + (tone - 0.5) * 2.0 * (hi_pk - 1200.0),
                            1.5 + (tone - 0.5) * 5.0,
                        )
                    };
                    bq0 = biquad_peaking(peak_hz, peak_db, 0.85, sr);
                    a0_t = one_pole_hz_coeff(max_hz, sr);
                } else if m == 1 {
                    a0_t = one_pole_hz_coeff(14_000.0 * exp10_db(-tone * 24.0), sr);
                } else if m == 7 {
                    let legacy = p[3] == 0.0 && p[4] == 0.0 && p[5] < 100.0;
                    let lo_db = if legacy { 0.0 } else { (norm_0_100(p[3]) - 0.5) * 24.0 };
                    let mid_db = if legacy { 0.0 } else { (norm_0_100(p[4]) - 0.5) * 30.0 };
                    let mid_hz = if p[5].is_finite() && p[5] >= 100.0 { p[5].clamp(200.0, 5000.0) } else { 800.0 };
                    bq0 = biquad_low_shelf(110.0, lo_db, sr);
                    bq1 = biquad_peaking(mid_hz, mid_db, 1.8, sr);
                    a0_t = one_pole_hz_coeff(900.0 + tone * 5200.0, sr);
                } else if m == 8 {
                    let bass_db = (norm_0_100(p[3]) - 0.5) * 24.0;
                    bq0 = biquad_low_shelf(140.0, bass_db, sr);
                    a0_t = one_pole_hz_coeff(900.0 + tone * 5200.0, sr);
                } else if !matches!(m, 3 | 4 | 6) {
                    a0_t = one_pole_hz_coeff(900.0 + tone * 5200.0, sr);
                }
                if m != 7 && m != 8 {
                    aux.tone_key = tone_key;
                    aux.tone_bq0 = bq0;
                    aux.tone_bq1 = bq1;
                    aux.tone_a0 = a0_t;
                }
                (bq0, bq1, bq0, bq0, a0_t, a0_t, a0_t)
            };
            let a_ds1_lo = if m == 6 { one_pole_hz_coeff(240.0, sr) } else { 0.0 };
            let a_ds1_hi = if m == 6 { one_pole_hz_coeff(1200.0, sr) } else { 0.0 };
            let a_pi_lo = if m == 3 { one_pole_hz_coeff(408.0, sr) } else { 0.0 };
            let a_pi_hi = if m == 3 { one_pole_hz_coeff(1810.0, sr) } else { 0.0 };
            let a_myth_tr = if m == 4 { one_pole_hz_coeff(408.0, sr) } else { 0.0 };
            let dst_c = DstBlockCoeffs::prepare(m, k0, k1, p, sr2);
            if m == 0 {
                dst_skreamer_block(ch, &dst_c, &gyr_bq, gyr_lp_a, vol, st, aux);
                return;
            }
            for s in ch.iter_mut() {
                let x = *s;
                let mid = 0.5 * (st[5] + x);
                st[5] = x;
                let y0 = dst_waveshape(m, mid, &dst_c, &mut st[1], aux);
                let y1 = dst_waveshape(m, x, &dst_c, &mut st[1], aux);
                st[1] = flush_denorm(st[1]);
                let y = dc_block_st(st, 0.5 * (y0 + y1));
                let out = if matches!(m, 0 | 2 | 10) {
                    // Active gyrator Tone: warm ~720 Hz roll-off -> mid hump -> 2.4-3.1 kHz presence peak
                    let y_pk = aux.bq0.process(y, gyr_bq[0], gyr_bq[1], gyr_bq[2], gyr_bq[3], gyr_bq[4]);
                    st[2] = flush_denorm(st[2] + gyr_lp_a * (y_pk - st[2]));
                    st[2]
                } else if m == 1 {
                    // Reverse passive Filter: 0=bright 14 kHz -> 100=dark ~880 Hz
                    st[2] = flush_denorm(st[2] + rod_a * (y - st[2]));
                    st[2]
                } else if m == 3 {
                    st[2] = flush_denorm(st[2] + a_pi_lo * (y - st[2]));
                    aux.f3 = flush_denorm(aux.f3 + a_pi_hi * (y - aux.f3));
                    match sw3 {
                        2 => y * 1.12,
                        1 => st[2] * (1.0 - tone * 0.55) + (y - st[2]) * (0.55 + tone * 0.65),
                        _ => st[2] * (1.0 - tone) + (y - aux.f3) * tone * 1.55,
                    }
                } else if m == 4 {
                    st[2] = flush_denorm(st[2] + a_myth_tr * (y - st[2]));
                    let hi = y - st[2];
                    st[2] + hi * (0.45 + tone * 1.35)
                } else if m == 6 {
                    // Classic ~500 Hz mid-scooped passive tilt stack
                    st[2] = flush_denorm(st[2] + a_ds1_lo * (y - st[2]));
                    aux.f3 = flush_denorm(aux.f3 + a_ds1_hi * (y - aux.f3));
                    st[2] * (1.0 - tone * 0.85) + (y - aux.f3) * (0.25 + tone * 1.25)
                } else if m == 7 {
                    let y_lo = aux.bq0.process(y, met_lo_c[0], met_lo_c[1], met_lo_c[2], met_lo_c[3], met_lo_c[4]);
                    let y_mid = aux.bq1.process(y_lo, met_mid_c[0], met_mid_c[1], met_mid_c[2], met_mid_c[3], met_mid_c[4]);
                    st[2] = flush_denorm(st[2] + gen_lp_a * (y_mid - st[2]));
                    st[2]
                } else if m == 8 {
                    let y_lo = aux.bq0.process(y, pb_lo_c[0], pb_lo_c[1], pb_lo_c[2], pb_lo_c[3], pb_lo_c[4]);
                    st[2] = flush_denorm(st[2] + gen_lp_a * (y_lo - st[2]));
                    st[2]
                } else {
                    st[2] = flush_denorm(st[2] + gen_lp_a * (y - st[2]));
                    st[2]
                };
                let raw_out = out * vol;
                *s = if matches!(m, 0 | 2 | 10) {
                    // 9V op-amp output rail soft-ceiling on TS-family overdrives:
                    // bit-exact linear below 1.80, smoothly limits extreme bass smashes toward 2.60.
                    let a = raw_out.abs();
                    if a <= 1.80 {
                        raw_out
                    } else {
                        let y = 1.80 + 0.80 * fast_tanh((a - 1.80) / 0.80);
                        if raw_out < 0.0 { -y } else { y }
                    }
                } else {
                    raw_out
                };
            }
        }
        // ---------------- EQ (Tilt / Mid Boost via EqModel) ----------------
        (crate::CAT_EQ, _) => match crate::EqModel::from_usize(model) {
            crate::EqModel::Tilt => {
                // Tilt EQ: p[3]=Voicing (0=Wide 250/2200 Hz, 1=Tight 160/3200 Hz)
                let tight = p[3].is_finite() && p[3] >= 0.5;
                let tilt_db = (0.5 - k0) * 16.0;
                let g_lo = db_to_gain(tilt_db);
                let g_mid = db_to_gain((k1 - 0.5) * 18.0);
                let g_hi = db_to_gain(-tilt_db + (k2 - 0.5) * 18.0);
                let c_lo = one_pole_hz_coeff(if tight { 160.0 } else { 250.0 }, sr);
                let c_hi = one_pole_hz_coeff(if tight { 3200.0 } else { 2200.0 }, sr);
                for s in ch.iter_mut() {
                    let x = *s;
                    st[2] = flush_denorm(st[2] + c_lo * (x - st[2]));
                    st[1] = flush_denorm(st[1] + c_hi * (x - st[1]));
                    let mid = st[1] - st[2];
                    let hi = x - st[1];
                    *s = st[2] * g_lo + mid * g_mid + hi * g_hi;
                }
            }
            _ => {
                // Mid Boost: p[3]=Voicing (0=Wide, 1=Tight focused mid)
                let tight = p[3].is_finite() && p[3] >= 0.5;
                let g_lo = db_to_gain((k0 - 0.5) * 16.0);
                let g_mid = db_to_gain(k1 * 15.0 + if tight { 2.0 } else { 0.0 });
                let g_hi = db_to_gain((k2 - 0.5) * 16.0);
                let c_lo = one_pole_hz_coeff(if tight { 360.0 } else { 250.0 }, sr);
                let c_hi = one_pole_hz_coeff(if tight { 1800.0 } else { 2200.0 }, sr);
                for s in ch.iter_mut() {
                    let x = *s;
                    st[2] = flush_denorm(st[2] + c_lo * (x - st[2]));
                    st[1] = flush_denorm(st[1] + c_hi * (x - st[1]));
                    let mid = st[1] - st[2];
                    let hi = x - st[1];
                    *s = st[2] * g_lo + mid * g_mid + hi * g_hi;
                }
            }
        }
        _ => {}
    }
}

#[inline(always)]
fn apply_cab_filters(block: &mut [f32], lo_state: &mut f32, hi_state: &mut f32, lo_alpha: f32, hi_alpha: f32) {
    if hi_alpha >= 0.9999 {
        for s in block.iter_mut() {
            *lo_state = flush_denorm(*lo_state + lo_alpha * (*s - *lo_state));
            let hp = *s - *lo_state;
            *hi_state = hp;
            *s = hp;
        }
        return;
    }
    for s in block.iter_mut() {
        *lo_state = flush_denorm(*lo_state + lo_alpha * (*s - *lo_state));
        let hp = *s - *lo_state;
        *hi_state = flush_denorm(*hi_state + hi_alpha * (hp - *hi_state));
        *s = *hi_state;
    }
}

#[inline(never)]
fn convolve_fir_channel(
    hist: &mut [f32; IR_HIST_LEN],
    coeffs_rev: &[f32; MAX_IR_TAPS],
    active_taps: usize,
    block: &mut [f32],
    level: f32,
) {
    let taps = active_taps.clamp(64, MAX_IR_TAPS) & !3;
    let start = MAX_IR_TAPS - taps;
    let coeffs = &coeffs_rev[start..MAX_IR_TAPS];
    let n = block.len();
    hist[MAX_IR_TAPS..MAX_IR_TAPS + n].copy_from_slice(block);
    let hist_base = start + 1;
    let n8 = n & !7;
    let n4 = n & !3;
    let mut i = 0usize;
    while i < n8 {
        let y8 = fir_dot8_f32(&hist[hist_base + i..hist_base + i + taps + 7], coeffs);
        block[i] = y8[0] * level;
        block[i + 1] = y8[1] * level;
        block[i + 2] = y8[2] * level;
        block[i + 3] = y8[3] * level;
        block[i + 4] = y8[4] * level;
        block[i + 5] = y8[5] * level;
        block[i + 6] = y8[6] * level;
        block[i + 7] = y8[7] * level;
        i += 8;
    }
    while i < n4 {
        let y4 = fir_dot4_f32(&hist[hist_base + i..hist_base + i + taps + 3], coeffs);
        block[i] = y4[0] * level;
        block[i + 1] = y4[1] * level;
        block[i + 2] = y4[2] * level;
        block[i + 3] = y4[3] * level;
        i += 4;
    }
    for i in n4..n {
        block[i] = fir_dot_f32(&hist[hist_base + i..hist_base + i + taps], coeffs) * level;
    }
    hist.copy_within(start + n..n + MAX_IR_TAPS, start);
}

#[allow(clippy::too_many_arguments)]
#[cold]
#[inline(never)]
fn upols_apply_xfade(
    fdl: &[[f32; IR_FFT_LEN]; IR_MAX_PARTS],
    part_fft: &[[f32; IR_FFT_LEN]; IR_MAX_PARTS],
    cur_head: usize,
    min_p: usize,
    old_parts: usize,
    num_parts: usize,
    time_base: &[f32; IR_FFT_LEN],
    block: &mut [f32],
    level: f32,
) {
    let max_p = old_parts.max(num_parts);
    let mut acc_delta = [0.0f32; IR_FFT_LEN];
    for p in min_p..max_p {
        let slot = (cur_head + IR_MAX_PARTS - p) & (IR_MAX_PARTS - 1);
        fft_cmac_64_bins(&fdl[slot], &part_fft[p], &mut acc_delta);
    }
    let mut time_delta = [0.0f32; IR_FFT_LEN];
    irfft_128(&acc_delta, &mut time_delta, 1.0);
    let step_up = num_parts > old_parts;
    const INV_64: f32 = 1.0 / (IR_PART_LEN as f32);
    for i in 0..IR_PART_LEN {
        let t = ((i + 1) as f32) * INV_64;
        let w = if step_up { t } else { 1.0 - t };
        block[i] = (time_base[IR_PART_LEN + i] + time_delta[IR_PART_LEN + i] * w) * level;
    }
}

#[allow(clippy::too_many_arguments)]
#[cfg_attr(target_os = "none", unsafe(link_section = ".text.itcm_dsp"))]
fn upols_convolve_channel(
    prev_in: &mut [f32; IR_PART_LEN],
    fdl: &mut [[f32; IR_FFT_LEN]; IR_MAX_PARTS],
    part_fft: &[[f32; IR_FFT_LEN]; IR_MAX_PARTS],
    head: &mut u8,
    num_parts: usize,
    xfade_from: Option<usize>,
    block: &mut [f32],
    level: f32,
) -> usize {
    if block.len() < IR_PART_LEN {
        return *head as usize;
    }

    let mut time_buf = AlignedFft([0.0f32; IR_FFT_LEN]);
    // Safety: `block.len() >= IR_PART_LEN`, `prev_in.len() == IR_PART_LEN`, `time_buf.0.len() == 2 * IR_PART_LEN`.
    unsafe {
        core::ptr::copy_nonoverlapping(prev_in.as_ptr(), time_buf.0.as_mut_ptr(), IR_PART_LEN);
        core::ptr::copy_nonoverlapping(
            block.as_ptr(),
            time_buf.0.as_mut_ptr().add(IR_PART_LEN),
            IR_PART_LEN,
        );
        core::ptr::copy_nonoverlapping(block.as_ptr(), prev_in.as_mut_ptr(), IR_PART_LEN);
    }

    let cur_head = (*head as usize) & (IR_MAX_PARTS - 1);
    rfft_128(&time_buf.0, unsafe { fdl.get_unchecked_mut(cur_head) });

    let min_p = xfade_from
        .map(|old| old.min(num_parts))
        .unwrap_or(num_parts)
        .min(IR_MAX_PARTS);
    let mut acc = AlignedFft([0.0f32; IR_FFT_LEN]);
    for p in 0..min_p {
        let slot = (cur_head + IR_MAX_PARTS - p) & (IR_MAX_PARTS - 1);
        // Safety: `slot < IR_MAX_PARTS` (masked) and `p < min_p <= IR_MAX_PARTS`.
        unsafe {
            fft_cmac_64_bins(fdl.get_unchecked(slot), part_fft.get_unchecked(p), &mut acc.0);
        }
    }

    irfft_128(&acc.0, &mut time_buf.0, 1.0);

    if let Some(old_parts) = xfade_from {
        upols_apply_xfade(
            fdl,
            part_fft,
            cur_head,
            min_p,
            old_parts,
            num_parts,
            &time_buf.0,
            block,
            level,
        );
    } else {
        for i in 0..IR_PART_LEN {
            // Safety: `i < IR_PART_LEN <= block.len()` and `IR_PART_LEN + i < IR_FFT_LEN`.
            unsafe {
                *block.get_unchecked_mut(i) = *time_buf.0.get_unchecked(IR_PART_LEN + i) * level;
            }
        }
    }

    *head = ((cur_head + 1) & (IR_MAX_PARTS - 1)) as u8;
    cur_head
}

/// Linear fractional delay interpolation over a fixed-capacity power-of-two `f32` ring buffer (zero bounds checks).
#[cfg_attr(target_os = "none", unsafe(link_section = ".text.itcm_dsp"))]
#[inline(always)]
fn read_linear_pow2<const CAP: usize, const MASK: usize>(buf: &[f32; CAP], write_idx: usize, delay_samples: f32) -> f32 {
    const { assert!(MASK < CAP); }
    let d = if delay_samples.is_finite() { delay_samples.max(0.0) } else { 0.0 };
    let d_int = d as u32 as usize;
    let t = d - d_int as f32;
    let len = MASK + 1;
    let i0 = (write_idx.wrapping_add(len).wrapping_sub(d_int & MASK)) & MASK;
    let i1 = (i0.wrapping_add(len).wrapping_sub(1)) & MASK;
    let y0 = buf[i0];
    let y1 = buf[i1];
    y0 + t * (y1 - y0)
}

/// 4-point Catmull-Rom / Cubic Hermite fractional delay interpolation over a fixed-capacity power-of-two `f32` ring buffer.
#[cfg_attr(target_os = "none", unsafe(link_section = ".text.itcm_dsp"))]
#[inline(always)]
fn read_cubic_hermite_pow2<const CAP: usize, const MASK: usize>(buf: &[f32; CAP], write_idx: usize, delay_samples: f32) -> f32 {
    const { assert!(MASK < CAP); }
    let d = if delay_samples.is_finite() { delay_samples.max(0.0) } else { 0.0 };
    let d_int = d as u32 as usize;
    let t = d - d_int as f32;
    let len = MASK + 1;
    let i0 = (write_idx.wrapping_add(len).wrapping_sub(d_int & MASK)) & MASK;
    if t < 1e-5 {
        return buf[i0];
    }
    let im1 = i0.wrapping_add(1) & MASK;
    let i1 = i0.wrapping_add(len).wrapping_sub(1) & MASK;
    let i2 = i0.wrapping_add(len).wrapping_sub(2) & MASK;
    let ym1 = buf[im1];
    let y0 = buf[i0];
    let y1 = buf[i1];
    let y2 = buf[i2];
    let c0 = y0;
    let c1 = 0.5 * (y1 - ym1);
    let c2 = ym1 - 2.5 * y0 + 2.0 * y1 - 0.5 * y2;
    let c3 = 0.5 * (y2 - ym1) + 1.5 * (y0 - y1);
    ((c3 * t + c2) * t + c1) * t + c0
}

#[inline]
fn sync_div_ms(div_idx: usize, bpm: u16) -> Option<f32> {
    if div_idx == 0 {
        return None;
    }
    let b = (bpm.clamp(40, 250)) as f32;
    let q_ms = 60_000.0 / b;
    let ms = match div_idx {
        1 => q_ms,          // 1/4
        2 => q_ms * 0.75,   // 1/8D
        3 => q_ms * 0.5,    // 1/8
        4 => q_ms * 0.6667, // 1/4T
        5 => q_ms * 0.25,   // 1/16
        _ => q_ms * 2.0,    // 1/2
    };
    Some(ms.clamp(1.0, 2000.0))
}

#[inline]
fn one_pole_hz_coeff(hz: f32, sr: f32) -> f32 {
    let w = TAU * hz.clamp(5.0, sr * 0.45) / sr.max(44_100.0);
    (w / (1.0 + w)).clamp(0.0005, 0.99)
}

#[inline]
fn one_pole_ms_coeff(ms: f32, sr: f32) -> f32 {
    let samples = (ms.max(0.2) * 0.001 * sr.max(44_100.0)).max(1.0);
    (1.0 / (1.0 + samples)).clamp(0.00005, 0.99)
}

#[inline]
pub(crate) fn fast_sin_rad(rad: f32) -> f32 {
    fast_sin(rad * 0.159_154_94)
}

#[inline]
pub(crate) fn fast_cos_rad(rad: f32) -> f32 {
    fast_sin(rad * 0.159_154_94 + 0.25)
}

fn biquad_butterworth_hpf(hz: f32, sr: f32) -> [f32; 5] {
    let w0 = TAU * hz.clamp(15.0, sr * 0.42) / sr;
    let c = fast_cos_rad(w0);
    let alpha = fast_sin_rad(w0) * FRAC_1_SQRT_2;
    let a0 = 1.0 + alpha;
    let inv = 1.0 / a0;
    [
        ((1.0 + c) * 0.5) * inv,
        (-(1.0 + c)) * inv,
        ((1.0 + c) * 0.5) * inv,
        (-2.0 * c) * inv,
        (1.0 - alpha) * inv,
    ]
}

fn biquad_butterworth_lpf(hz: f32, sr: f32) -> [f32; 5] {
    let w0 = TAU * hz.clamp(100.0, sr * 0.44) / sr;
    let c = fast_cos_rad(w0);
    let alpha = fast_sin_rad(w0) * FRAC_1_SQRT_2;
    let a0 = 1.0 + alpha;
    let inv = 1.0 / a0;
    [
        ((1.0 - c) * 0.5) * inv,
        (1.0 - c) * inv,
        ((1.0 - c) * 0.5) * inv,
        (-2.0 * c) * inv,
        (1.0 - alpha) * inv,
    ]
}

fn biquad_peaking(hz: f32, gain_db: f32, q: f32, sr: f32) -> [f32; 5] {
    let w0 = TAU * hz.clamp(25.0, sr * 0.43) / sr;
    let c = fast_cos_rad(w0);
    let s = fast_sin_rad(w0);
    let a = exp10_db(gain_db * 0.5); // 10^(db/40)
    let alpha = s / (2.0 * q.clamp(0.25, 12.0));
    let a0 = 1.0 + alpha / a;
    let inv = 1.0 / a0;
    [
        (1.0 + alpha * a) * inv,
        (-2.0 * c) * inv,
        (1.0 - alpha * a) * inv,
        (-2.0 * c) * inv,
        (1.0 - alpha / a) * inv,
    ]
}

fn biquad_low_shelf(hz: f32, gain_db: f32, sr: f32) -> [f32; 5] {
    let w0 = TAU * hz.clamp(25.0, sr * 0.42) / sr;
    let c = fast_cos_rad(w0);
    let s = fast_sin_rad(w0);
    let a = exp10_db(gain_db * 0.5);
    let two_sqrt_a_alpha = 2.0 * sqrt_f32(a) * (s * 0.816_496_6); // S = 0.75
    let a0 = (a + 1.0) + (a - 1.0) * c + two_sqrt_a_alpha;
    let inv = 1.0 / a0;
    [
        (a * ((a + 1.0) - (a - 1.0) * c + two_sqrt_a_alpha)) * inv,
        (2.0 * a * ((a - 1.0) - (a + 1.0) * c)) * inv,
        (a * ((a + 1.0) - (a - 1.0) * c - two_sqrt_a_alpha)) * inv,
        (-2.0 * ((a - 1.0) + (a + 1.0) * c)) * inv,
        ((a + 1.0) + (a - 1.0) * c - two_sqrt_a_alpha) * inv,
    ]
}

#[allow(dead_code)]
fn biquad_high_shelf(hz: f32, gain_db: f32, sr: f32) -> [f32; 5] {
    let w0 = TAU * hz.clamp(250.0, sr * 0.43) / sr;
    let c = fast_cos_rad(w0);
    let s = fast_sin_rad(w0);
    let a = exp10_db(gain_db * 0.5);
    let two_sqrt_a_alpha = 2.0 * sqrt_f32(a) * (s * 0.816_496_6);
    let a0 = (a + 1.0) - (a - 1.0) * c + two_sqrt_a_alpha;
    let inv = 1.0 / a0;
    [
        (a * ((a + 1.0) + (a - 1.0) * c + two_sqrt_a_alpha)) * inv,
        (-2.0 * a * ((a - 1.0) + (a + 1.0) * c)) * inv,
        (a * ((a + 1.0) + (a - 1.0) * c - two_sqrt_a_alpha)) * inv,
        (2.0 * ((a - 1.0) - (a + 1.0) * c)) * inv,
        ((a + 1.0) - (a - 1.0) * c - two_sqrt_a_alpha) * inv,
    ]
}

fn biquad_low_shelf_q(hz: f32, gain_db: f32, q: f32, sr: f32) -> [f32; 5] {
    let w0 = TAU * hz.clamp(25.0, sr * 0.42) / sr;
    let c = fast_cos_rad(w0);
    let s = fast_sin_rad(w0);
    let a = exp10_db(gain_db * 0.5);
    let alpha = s / (2.0 * q.clamp(0.1, 12.0));
    let two_sqrt_a_alpha = 2.0 * sqrt_f32(a) * alpha;
    let a0 = (a + 1.0) + (a - 1.0) * c + two_sqrt_a_alpha;
    let inv = 1.0 / a0;
    [
        (a * ((a + 1.0) - (a - 1.0) * c + two_sqrt_a_alpha)) * inv,
        (2.0 * a * ((a - 1.0) - (a + 1.0) * c)) * inv,
        (a * ((a + 1.0) - (a - 1.0) * c - two_sqrt_a_alpha)) * inv,
        (-2.0 * ((a - 1.0) + (a + 1.0) * c)) * inv,
        ((a + 1.0) + (a - 1.0) * c - two_sqrt_a_alpha) * inv,
    ]
}

fn biquad_high_shelf_q(hz: f32, gain_db: f32, q: f32, sr: f32) -> [f32; 5] {
    let w0 = TAU * hz.clamp(250.0, sr * 0.43) / sr;
    let c = fast_cos_rad(w0);
    let s = fast_sin_rad(w0);
    let a = exp10_db(gain_db * 0.5);
    let alpha = s / (2.0 * q.clamp(0.1, 12.0));
    let two_sqrt_a_alpha = 2.0 * sqrt_f32(a) * alpha;
    let a0 = (a + 1.0) - (a - 1.0) * c + two_sqrt_a_alpha;
    let inv = 1.0 / a0;
    [
        (a * ((a + 1.0) + (a - 1.0) * c + two_sqrt_a_alpha)) * inv,
        (-2.0 * a * ((a - 1.0) + (a + 1.0) * c)) * inv,
        (a * ((a + 1.0) + (a - 1.0) * c - two_sqrt_a_alpha)) * inv,
        (2.0 * ((a - 1.0) - (a + 1.0) * c)) * inv,
        ((a + 1.0) - (a - 1.0) * c - two_sqrt_a_alpha) * inv,
    ]
}

/// Computes exact 7-biquad filter coefficients `[LoCut, B1..B5, HiCut]`, active-band bitmask
/// (`bit 7 = flat skip`), and linear Output Level for `EqModel::Para5Band`.
pub fn peq5_coeffs_and_flags(p: &[f32; crate::MAX_SLOT_PARAMS], sr: f32) -> ([[f32; 5]; 7], u8, f32) {
    const ID: [f32; 5] = [1.0, 0.0, 0.0, 0.0, 0.0];
    let cf = |v: f32, lo: f32, hi: f32, def: f32| if v.is_finite() { v.clamp(lo, hi) } else { def };
    let lo_cut = cf(p[0], 20.0, 500.0, 20.0);
    let b1_f = cf(p[1], 30.0, 400.0, 100.0);
    let b1_g = cf(p[2], -15.0, 15.0, 0.0);
    let b1_q = cf(p[3], 0.3, 10.0, 0.7);
    let b2_f = cf(p[4], 100.0, 1200.0, 320.0);
    let b2_g = cf(p[5], -15.0, 15.0, 0.0);
    let b2_q = cf(p[6], 0.3, 10.0, 1.4);
    let b3_f = cf(p[7], 250.0, 4000.0, 1000.0);
    let b3_g = cf(p[8], -15.0, 15.0, 0.0);
    let b3_q = cf(p[9], 0.3, 10.0, 1.4);
    let b4_f = cf(p[10], 800.0, 8000.0, 3200.0);
    let b4_g = cf(p[11], -15.0, 15.0, 0.0);
    let b4_q = cf(p[12], 0.3, 10.0, 1.4);
    let b5_f = cf(p[13], 2000.0, 16000.0, 8000.0);
    let b5_g = cf(p[14], -15.0, 15.0, 0.0);
    let b5_q = cf(p[15], 0.3, 10.0, 0.7);
    let hi_cut = cf(p[16], 2000.0, 20000.0, 20000.0);
    let level_db = cf(p[17], -15.0, 15.0, 0.0);

    let sr = sr.max(44_100.0);
    let mut coeffs = [ID; 7];
    let mut flags = 0u8;
    if lo_cut > 22.0 {
        coeffs[0] = biquad_butterworth_hpf(lo_cut, sr);
        flags |= 1 << 0;
    }
    if b1_g.abs() > 0.05 {
        coeffs[1] = if b1_q <= 0.75 {
            biquad_low_shelf_q(b1_f, b1_g, b1_q, sr)
        } else {
            biquad_peaking(b1_f, b1_g, b1_q, sr)
        };
        flags |= 1 << 1;
    }
    if b2_g.abs() > 0.05 {
        coeffs[2] = biquad_peaking(b2_f, b2_g, b2_q, sr);
        flags |= 1 << 2;
    }
    if b3_g.abs() > 0.05 {
        coeffs[3] = biquad_peaking(b3_f, b3_g, b3_q, sr);
        flags |= 1 << 3;
    }
    if b4_g.abs() > 0.05 {
        coeffs[4] = biquad_peaking(b4_f, b4_g, b4_q, sr);
        flags |= 1 << 4;
    }
    if b5_g.abs() > 0.05 {
        coeffs[5] = if b5_q <= 0.75 {
            biquad_high_shelf_q(b5_f, b5_g, b5_q, sr)
        } else {
            biquad_peaking(b5_f, b5_g, b5_q, sr)
        };
        flags |= 1 << 5;
    }
    if hi_cut < 19_500.0 {
        coeffs[6] = biquad_butterworth_lpf(hi_cut, sr);
        flags |= 1 << 6;
    }
    if flags == 0 && level_db.abs() <= 0.05 {
        flags |= 0x80;
    }
    (coeffs, flags, exp10_db(level_db))
}

/// Evaluates exact 5-Band Parametric EQ magnitude response in dB at `freq_hz` (`no_std` for LCD/Desktop/tests).
pub fn peq5_response_db(p: &[f32; crate::MAX_SLOT_PARAMS], freq_hz: f32, sr: f32) -> f32 {
    let (coeffs, flags, lvl) = peq5_coeffs_and_flags(p, sr);
    if (flags & 0x80) != 0 {
        return 0.0;
    }
    let sr = sr.max(44_100.0);
    let w = TAU * freq_hz.clamp(10.0, sr * 0.45) / sr;
    let cw = fast_cos_rad(w);
    let sw = fast_sin_rad(w);
    let c2w = cw * cw - sw * sw;
    let s2w = 2.0 * cw * sw;
    let mut mag_sq = lvl * lvl;
    for i in 0..7 {
        if (flags & (1u8 << i)) == 0 {
            continue;
        }
        let [b0, b1, b2, a1, a2] = coeffs[i];
        let nr = b0 + b1 * cw + b2 * c2w;
        let ni = -b1 * sw - b2 * s2w;
        let dr = 1.0 + a1 * cw + a2 * c2w;
        let di = -a1 * sw - a2 * s2w;
        let den = (dr * dr + di * di).max(1.0e-18);
        mag_sq *= ((nr * nr + ni * ni) / den).clamp(1.0e-12, 1.0e6);
    }
    // Convert `mag_sq` to `10 * log10(mag_sq)` without libm: `10/ln(10) * ln(x) = 3.0102999566 * log2(x)`.
    let mag_sq = mag_sq.clamp(1.0e-6, 1.0e6);
    let bits = mag_sq.to_bits();
    let e = ((bits >> 23) as i32 - 127) as f32;
    let m = f32::from_bits((bits & 0x007F_FFFF) | 0x3F80_0000) - 1.0;
    let log2_v = e
        + core::f32::consts::LOG2_E * m * (1.0 - 0.5 * m + 0.333_333 * m * m - 0.25 * m * m * m);
    (3.010_3 * log2_v).clamp(-36.0, 24.0)
}

/// Maps an EQ block (`cat == CAT_EQ`, `EqModel::Para5Band` or `EqModel::Tilt`) into preview EQ bands.
pub fn peq_block_as_global_eq(model_idx: usize, p: &[f32; crate::MAX_SLOT_PARAMS]) -> Option<GlobalSettings> {
    use crate::{EqModel, GlobalEqBand};
    let mut g = GlobalSettings::defaults();
    g.eq_enabled = true;
    g.eq_band_types = 0; // LowShelf on band 0, Peak on bands 1-2, HighShelf on band 3
    let finite_or = |v: f32, def: f32| if v.is_finite() { v } else { def };
    let r_i32 = |v: f32| -> i32 {
        if v >= 0.0 { (v + 0.5) as i32 } else { (v - 0.5) as i32 }
    };
    match EqModel::from_usize(model_idx) {
        EqModel::Para5Band => {
            let lo_cut = finite_or(p[0], 20.0).clamp(20.0, 500.0);
            let b1_f = finite_or(p[1], 100.0).clamp(30.0, 400.0);
            let b1_g = finite_or(p[2], 0.0).clamp(-15.0, 15.0);
            let b1_q = finite_or(p[3], 0.7).clamp(0.3, 10.0);
            let b2_f = finite_or(p[4], 320.0).clamp(100.0, 1200.0);
            let b2_g = finite_or(p[5], 0.0).clamp(-15.0, 15.0);
            let b2_q = finite_or(p[6], 1.4).clamp(0.3, 10.0);
            let b3_f = finite_or(p[7], 1000.0).clamp(250.0, 4000.0);
            let b3_g = finite_or(p[8], 0.0).clamp(-15.0, 15.0);
            let b3_q = finite_or(p[9], 1.4).clamp(0.3, 10.0);
            let b5_f = finite_or(p[13], 8000.0).clamp(2000.0, 16000.0);
            let b5_g = finite_or(p[14], 0.0).clamp(-15.0, 15.0);
            let b5_q = finite_or(p[15], 0.7).clamp(0.3, 10.0);
            let hi_cut = finite_or(p[16], 20000.0).clamp(2000.0, 20000.0);

            g.eq_low_cut_hz = if lo_cut > 22.0 { r_i32(lo_cut) as u16 } else { 0 };
            g.eq_high_cut_hz = if hi_cut < 19_500.0 { r_i32(hi_cut) as u16 } else { 0 };
            g.eq_bands = [
                GlobalEqBand {
                    freq_hz: r_i32(b1_f) as u16,
                    gain_db10: r_i32(b1_g * 10.0) as i16,
                    q_x10: r_i32(b1_q * 10.0) as u8,
                },
                GlobalEqBand {
                    freq_hz: r_i32(b2_f) as u16,
                    gain_db10: r_i32(b2_g * 10.0) as i16,
                    q_x10: r_i32(b2_q * 10.0) as u8,
                },
                GlobalEqBand {
                    freq_hz: r_i32(b3_f) as u16,
                    gain_db10: r_i32(b3_g * 10.0) as i16,
                    q_x10: r_i32(b3_q * 10.0) as u8,
                },
                GlobalEqBand {
                    freq_hz: r_i32(b5_f) as u16,
                    gain_db10: r_i32(b5_g * 10.0) as i16,
                    q_x10: r_i32(b5_q * 10.0) as u8,
                },
            ];
            Some(g)
        }
        _ => None,
    }
}

pub fn global_peq_coeffs(g: &GlobalSettings, sr: f32) -> ([[f32; 5]; 6], u8) {
    const ID: [f32; 5] = [1.0, 0.0, 0.0, 0.0, 0.0];
    let sr = sr.max(44_100.0);
    let mut coeffs = [ID; 6];
    let mut mask = 0u8;
    if (20..=500).contains(&g.eq_low_cut_hz) {
        coeffs[0] = biquad_butterworth_hpf(g.eq_low_cut_hz as f32, sr);
        mask |= 1;
    }
    for (idx, band) in g.eq_bands.iter().enumerate() {
        let g_db = (band.gain_db10.clamp(-120, 120) as f32) * 0.1;
        if g_db.abs() > 0.05 {
            let freq = (band.freq_hz as f32).clamp(20.0, 20000.0);
            let q = (band.q_x10.clamp(3, 100) as f32) * 0.1;
            coeffs[1 + idx] = match idx {
                0 if (g.eq_band_types & 1) == 0 => biquad_low_shelf_q(freq, g_db, q, sr),
                3 if (g.eq_band_types & 2) == 0 => biquad_high_shelf_q(freq.max(250.0), g_db, q, sr),
                _ => biquad_peaking(freq, g_db, q, sr),
            };
            mask |= 1u8 << (1 + idx);
        }
    }
    if (1000..=20000).contains(&g.eq_high_cut_hz) {
        coeffs[5] = biquad_butterworth_lpf(g.eq_high_cut_hz as f32, sr);
        mask |= 1u8 << 5;
    }
    (coeffs, mask)
}

/// Evaluates the exact mathematical magnitude response (dB) of `GlobalSettings` at `freq_hz` (`20..=20000`).
pub fn eval_global_eq_mag_db(g: &GlobalSettings, freq_hz: f32, sr: f32) -> f32 {
    let sr = sr.max(44_100.0);
    let (coeffs, mask) = global_peq_coeffs(g, sr);
    if mask == 0 {
        return 0.0;
    }
    let w = TAU * freq_hz.clamp(10.0, sr * 0.45) / sr;
    let c1 = fast_cos_rad(w);
    let s1 = fast_sin_rad(w);
    let c2 = 2.0 * c1 * c1 - 1.0;
    let s2 = 2.0 * s1 * c1;
    let mut mag2_acc = 1.0f32;
    let mut db_acc = 0.0f32;
    for (stage, c) in coeffs.iter().enumerate() {
        if (mask & (1u8 << stage)) == 0 {
            continue;
        }
        let nr = c[0] + c[1] * c1 + c[2] * c2;
        let ni = -(c[1] * s1 + c[2] * s2);
        let dr = 1.0 + c[3] * c1 + c[4] * c2;
        let di = -(c[3] * s1 + c[4] * s2);
        let num2 = nr * nr + ni * ni;
        let den2 = (dr * dr + di * di).max(1e-12);
        mag2_acc *= num2 / den2;
        if mag2_acc < 1e-6 || mag2_acc > 1e6 {
            db_acc += 3.010_3 * fast_log2(mag2_acc.max(1e-12));
            mag2_acc = 1.0;
        }
    }
    db_acc + 3.010_3 * fast_log2(mag2_acc.max(1e-12))
}

#[inline]
fn exp2_f32(x: f32) -> f32 {
    let xc = x.clamp(-12.0, 12.0);
    let i = if xc >= 0.0 { xc as i32 } else { xc as i32 - 1 };
    let f = xc - i as f32;
    let p = 1.0 + f * (LN_2 + f * (0.240_226_5 + f * (0.055_504_1 + f * 0.009_618_1)));
    f32::from_bits(((i + 127) as u32) << 23) * p
}

#[cfg_attr(target_os = "none", unsafe(link_section = ".text.itcm_dsp"))]
fn run_volume_stereo(left: &mut [f32], right: &mut [f32], p: &[f32], route: u8, smooth: &mut f32) {
    let raw_v = norm_0_100(p[0]);
    let min_v = if p[1].is_finite() { (p[1] / 100.0).clamp(0.0, 1.0) } else { 0.0 };
    let linear = p[2].is_finite() && p[2] >= 0.5;
    let shaped = if linear { raw_v } else { raw_v * (0.28 + 0.72 * raw_v) };
    let eff = min_v + (1.0 - min_v) * shaped;
    let target = eff * 1.4;
    for (l, r) in left.iter_mut().zip(right.iter_mut()) {
        *smooth = flush_denorm(*smooth + 0.02 * (target - *smooth));
        if route != 2 {
            *l *= *smooth;
        }
        if route != 1 {
            *r *= *smooth;
        }
    }
}

/// Continuous (C1) soft limiter: bit-exact linear below the 0.966 (-0.30 dBFS) knee, then tanh-compressed toward 1.0.
/// Never exceeds full scale and preserves clean -3 dBFS headroom with zero premature clipping.
#[inline(always)]
fn soft_limit(x: f32) -> f32 {
    const KNEE: f32 = 0.966;
    let a = x.abs();
    if a <= KNEE {
        x
    } else {
        let y = KNEE + (1.0 - KNEE) * fast_tanh((a - KNEE) / (1.0 - KNEE));
        if x < 0.0 { -y } else { y }
    }
}

/// `10^(db/20)` without libm (exp2 with polynomial mantissa), valid for roughly -60..+60 dB.
pub(crate) fn exp10_db_pub(db: f32) -> f32 {
    exp10_db(db)
}

pub(crate) fn fast_sin_pub(phase: f32) -> f32 {
    fast_sin(phase)
}

pub(crate) fn exp10_db(db: f32) -> f32 {
    let x = (db * 0.166_096_4).clamp(-30.0, 30.0); // db * log2(10)/20
    let i = if x >= 0.0 { x as i32 } else { x as i32 - 1 };
    let f = x - i as f32;
    let p = 1.0 + f * (LN_2 + f * (0.240_226_5 + f * (0.055_504_1 + f * 0.009_618_1)));
    f32::from_bits(((i + 127) as u32) << 23) * p
}

fn db_to_gain(db: f32) -> f32 {
    exp10_db(db).clamp(0.1, 8.0)
}

pub(crate) fn fast_log2(x: f32) -> f32 {
    if x <= 0.0 || !x.is_finite() {
        return 0.0;
    }
    let bits = x.to_bits();
    let exp = ((bits >> 23) & 0xFF) as i32 - 127;
    let m = f32::from_bits((bits & 0x007F_FFFF) | 0x3F80_0000);
    let t = (m - 1.0) / (m + 1.0);
    let t2 = t * t;
    exp as f32 + t * (2.88539008 + t2 * (0.9617967 + 0.577078 * t2))
}

#[inline(always)]
fn flush_denorm(x: f32) -> f32 {
    #[cfg(target_os = "none")]
    {
        // Hardware FPSCR.FZ=1 flushes subnormals in silicon; NR/COMP/OOD/DualAdc sanitize !is_finite() explicitly.
        x
    }
    #[cfg(not(target_os = "none"))]
    {
        if !x.is_finite() || x.abs() < 1e-20 { 0.0 } else { x }
    }
}

fn norm_0_100(v: f32) -> f32 {
    if v.is_finite() {
        (v / 100.0).clamp(0.0, 1.0)
    } else {
        0.5
    }
}

#[inline(always)]
fn wrap01_inc(ph: f32) -> f32 {
    if ph >= 1.0 {
        ph - 1.0
    } else if ph < 0.0 {
        ph + 1.0
    } else {
        ph
    }
}

#[inline(always)]
fn wrap01_any(x: f32) -> f32 {
    let i = if x >= 0.0 { x as i32 } else { x as i32 - 1 };
    let mut p = x - i as f32;
    if p >= 1.0 {
        p -= 1.0;
    } else if p < 0.0 {
        p += 1.0;
    }
    p
}

#[cfg_attr(target_os = "none", unsafe(link_section = ".text.itcm_dsp"))]
#[inline(always)]
fn soft_sat_fdn(x: f32) -> f32 {
    if !x.is_finite() {
        0.0
    } else {
        let a = x.abs();
        if a <= 0.65 {
            x
        } else {
            let s = 0.65 + 0.77 * fast_tanh((a - 0.65) * 1.298_701_3);
            if x < 0.0 { -s } else { s }
        }
    }
}

#[cfg_attr(target_os = "none", unsafe(link_section = ".text.itcm_dsp"))]
pub(crate) fn fast_tanh(x: f32) -> f32 {
    let x = x.clamp(-3.0, 3.0);
    let x2 = x * x;
    x * (27.0 + x2) / (27.0 + 9.0 * x2)
}

/// Bhaskara I clean-room sine approximation over normalized phase (any finite value wraps cleanly).
#[cfg_attr(target_os = "none", unsafe(link_section = ".text.itcm_dsp"))]
fn fast_sin(phase: f32) -> f32 {
    let fi = if phase >= 0.0 {
        phase as i32
    } else {
        phase as i32 - 1
    };
    let mut p = phase - fi as f32;
    if p < 0.0 {
        p += 1.0;
    } else if p >= 1.0 {
        p -= 1.0;
    }
    let (half, sign) = if p < 0.5 {
        (p * 360.0, 1.0f32)
    } else {
        ((p - 0.5) * 360.0, -1.0f32)
    };
    let num = 4.0 * half * (180.0 - half);
    let den = 40_500.0 - half * (180.0 - half);
    sign * (num / den.max(1.0))
}

pub(crate) fn sqrt_f32(x: f32) -> f32 {
    if x <= 0.0 || !x.is_finite() {
        return 0.0;
    }
    let mut y = x.max(1e-6);
    for _ in 0..8 {
        y = 0.5 * (y + x / y);
    }
    y
}

#[inline(always)]
fn dwt_cyccnt_inline() -> u32 {
    #[cfg(target_os = "none")]
    {
        unsafe { core::ptr::read_volatile(0xE000_1004 as *const u32) }
    }
    #[cfg(not(target_os = "none"))]
    {
        0
    }
}
