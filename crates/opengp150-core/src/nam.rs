// SPDX-License-Identifier: GPL-3.0-only
// OpenGP150-Core — Official NAM A2-Lite (23L x 3ch WaveNet) & OPNM v1/v2/v3 neural amp DSP engine.

use crate::simd_arm::{
    a2lite_conv_lrelu_head_tap_outer, a2lite_head_k16_tile12, a2lite_res3x3_tiles8, fma_f32,
    nam_conv1d_ch4_2out_block, nam_conv1d_ch8_4out_acc_block, nam_conv1d_ch8_4out_init_block,
    nam_res1x1_ch4_4out_block, nam_res1x1_ch8_4out_block, nam_tanh_skip_ch4_block,
    nam_tanh_skip_ch8_4ch_block,
};

pub const OPNM_MAGIC: [u8; 4] = *b"OPNM";
pub const OPNM_VERSION_V1: u16 = 1;
pub const OPNM_VERSION: u16 = 2;
pub const OPNM_VERSION_V3: u16 = 3;

pub const NAM_MAX_CHANNELS: usize = 8;
pub const NAM_MAX_LAYERS: usize = 6;
/// Contiguous legacy WaveNet history depth (`>= 1 + 2 * max_dilation`; `max_dilation <= 63`).
pub const NAM_RING_LEN: usize = 128;
pub const NAM_BLOCK_MAX: usize = 64;
const NAM_HIST_LEN: usize = NAM_RING_LEN + NAM_BLOCK_MAX;

/// Official NAM Architecture 2 (A2-Lite) constants matching `NeuralAmpModelerCore` & `t3k-embedded`.
pub const A2_LITE_CHANNELS: usize = 3;
pub const A2_LITE_LAYERS: usize = 23;
pub const A2_LITE_HEAD_K: usize = 16;
pub const A2_LITE_MAX_HEAD_DILATION: usize = 8;
pub const A2_LITE_WEIGHT_COUNT: usize = 1871;
pub const NAM_A2LITE_PREWARM_SAMPLES: usize = 6347;
const A2_HBUF_FLOATS: usize =
    A2_LITE_CHANNELS * ((A2_LITE_HEAD_K - 1) * A2_LITE_MAX_HEAD_DILATION + NAM_BLOCK_MAX);

pub const A2_LITE_DILATIONS: [u16; A2_LITE_LAYERS] = [
    1, 3, 7, 17, 41, 101, 239, 1, 3, 7, 17, 41, 101, 239, 1, 13, 1, 3, 7, 17, 41, 101, 239,
];
pub const A2_LITE_KERNELS: [u8; A2_LITE_LAYERS] = [
    6, 6, 6, 6, 6, 6, 6, 6, 6, 6, 6, 6, 6, 6, 15, 15, 6, 6, 6, 6, 6, 6, 6,
];

/// Cache-line (32-byte) aligned stack scratch buffer for Cortex-M7F L1 D-Cache & DMA/DSP bursts.
#[repr(C, align(32))]
struct AlignedBuf<const N: usize>([f32; N]);

/// Zero-wait-state 792 MHz DTCM mirror of the active A2-Lite weights (`7,484 B` in default `.bss`).
#[cfg(target_os = "none")]
#[repr(C, align(32))]
struct DtcmA2Weights {
    weights: [f32; A2_LITE_WEIGHT_COUNT],
}
#[cfg(target_os = "none")]
struct DtcmA2Mirror {
    key: core::cell::UnsafeCell<[u32; 4]>,
    data: core::cell::UnsafeCell<DtcmA2Weights>,
}
#[cfg(target_os = "none")]
unsafe impl Sync for DtcmA2Mirror {}
#[cfg(target_os = "none")]
static DTCM_A2_MIRROR: DtcmA2Mirror = DtcmA2Mirror {
    key: core::cell::UnsafeCell::new([0; 4]),
    data: core::cell::UnsafeCell::new(DtcmA2Weights {
        weights: [0.0; A2_LITE_WEIGHT_COUNT],
    }),
};

const fn build_a2_lookbacks() -> [usize; A2_LITE_LAYERS] {
    let mut out = [0usize; A2_LITE_LAYERS];
    let mut i = 0;
    while i < A2_LITE_LAYERS {
        out[i] = (A2_LITE_KERNELS[i] as usize - 1) * (A2_LITE_DILATIONS[i] as usize);
        i += 1;
    }
    out
}

const A2_LOOKBACKS: [usize; A2_LITE_LAYERS] = build_a2_lookbacks();

const fn build_a2_rb_layout() -> ([usize; A2_LITE_LAYERS], [usize; A2_LITE_LAYERS], usize) {
    let mut offs = [0usize; A2_LITE_LAYERS];
    let mut cols = [0usize; A2_LITE_LAYERS];
    let mut pos = 0usize;
    let mut i = 0;
    while i < A2_LITE_LAYERS {
        let c = A2_LOOKBACKS[i] + NAM_BLOCK_MAX;
        cols[i] = c;
        offs[i] = pos;
        // Live columns plus a `NAM_BLOCK_MAX`-column mirror, 3 f32 channels per column.
        pos += (c + NAM_BLOCK_MAX) * A2_LITE_CHANNELS;
        i += 1;
    }
    (offs, cols, pos)
}

const A2_RB_LAYOUT: ([usize; A2_LITE_LAYERS], [usize; A2_LITE_LAYERS], usize) = build_a2_rb_layout();
const A2_RB_OFFSETS: [usize; A2_LITE_LAYERS] = A2_RB_LAYOUT.0;
const A2_RB_COLS: [usize; A2_LITE_LAYERS] = A2_RB_LAYOUT.1;
pub const A2_RB_FLOATS: usize = A2_RB_LAYOUT.2; // 27,825 floats = 111,300 bytes

const fn build_a2_w_offsets() -> [usize; A2_LITE_LAYERS] {
    let mut offs = [0usize; A2_LITE_LAYERS];
    let mut pos = 3usize; // skip rechannel.w[0..3]
    let mut i = 0;
    while i < A2_LITE_LAYERS {
        offs[i] = pos;
        let k = A2_LITE_KERNELS[i] as usize;
        pos += k * 9 + 18;
        i += 1;
    }
    offs
}

const A2_W_OFFSETS: [usize; A2_LITE_LAYERS] = build_a2_w_offsets();
const A2_HEAD_W_OFF: usize = 1821;
const A2_HEAD_B_OFF: usize = 1869;
const A2_HEAD_SCALE_OFF: usize = 1870;

/// Q10 fixed-point unit (`1.0 == 1024`, dynamic range `+-31.999` in legacy v1/v2 `i16` wire weights).
pub const Q10_ONE: i32 = 1024;
const OPNM_V1_WIRE_LEN: usize = 2196;
const OPNM_V2_HDR_LEN: usize = 64;
const OPNM_V2_LAYER_BYTES: usize = (8 * 3 * 8 + 8 + 8 + 8 * 8 + 8 + 8) * 2; // 576 B/layer
pub const OPNM_V2_WIRE_LEN: usize = OPNM_V2_HDR_LEN + NAM_MAX_LAYERS * OPNM_V2_LAYER_BYTES; // 3520 B
const OPNM_V3_HDR_LEN: usize = 64;
pub const OPNM_V3_DATA_LEN: usize = OPNM_V3_HDR_LEN + A2_LITE_WEIGHT_COUNT * 4; // 7548 B
pub const OPNM_WIRE_LEN: usize = 7680; // Fits 3 x 4 KB NOR slot and 8 KiB USB SysEx limit

/// Bitwise IEEE 802.3 CRC32 (no lookup table, `no_std` flash/weight integrity check).
pub fn ieee_crc32(bytes: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFFu32;
    for &b in bytes {
        crc ^= b as u32;
        for _ in 0..8 {
            crc = if (crc & 1) != 0 {
                (crc >> 1) ^ 0xEDB8_8320
            } else {
                crc >> 1
            };
        }
    }
    !crc
}

/// Branchless pure-FPU Padé `[7/6]` `tanh(x)` approximation (`max err <= 9.6e-5` over all `f32`).
#[inline(always)]
pub fn lut_tanh(x: f32) -> f32 {
    let c = x.clamp(-4.97, 4.97);
    let x2 = c * c;
    let num = c * (135_135.0 + x2 * (17_325.0 + x2 * (378.0 + x2)));
    let den = 135_135.0 + x2 * (62_370.0 + x2 * (3_150.0 + 28.0 * x2));
    num / den
}

/// WaveNet nonlinear activation identifier stored in `OPNM` wire byte `8`.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NamActivation {
    Tanh = 0,
    FastTanh = 1,
    LeakyRelu = 2,
    Silu = 3,
}

impl NamActivation {
    pub fn from_u8(v: u8) -> Self {
        match v {
            1 => Self::FastTanh,
            2 => Self::LeakyRelu,
            3 => Self::Silu,
            _ => Self::Tanh,
        }
    }
}

/// One dilated 1D legacy WaveNet residual block (`kernel_size = 3`, max 8 channels).
#[derive(Clone, Copy)]
pub struct NamLayer {
    pub dilation: u16,
    pub conv_w: [[[f32; NAM_MAX_CHANNELS]; 3]; NAM_MAX_CHANNELS], // [oc][tap 0..3][ic]
    pub conv_b: [f32; NAM_MAX_CHANNELS],
    pub input_mixin_w: [f32; NAM_MAX_CHANNELS],
    pub res_w: [[f32; NAM_MAX_CHANNELS]; NAM_MAX_CHANNELS], // [oc][ic] 1x1 residual projection
    pub res_b: [f32; NAM_MAX_CHANNELS],
    pub head_w: [f32; NAM_MAX_CHANNELS], // 1x1 skip-to-head projection
}

impl NamLayer {
    pub const fn zeroed() -> Self {
        Self {
            dilation: 1,
            conv_w: [[[0.0; NAM_MAX_CHANNELS]; 3]; NAM_MAX_CHANNELS],
            conv_b: [0.0; NAM_MAX_CHANNELS],
            input_mixin_w: [0.0; NAM_MAX_CHANNELS],
            res_w: [[0.0; NAM_MAX_CHANNELS]; NAM_MAX_CHANNELS],
            res_b: [0.0; NAM_MAX_CHANNELS],
            head_w: [0.0; NAM_MAX_CHANNELS],
        }
    }
}

/// Zero-alloc fixed-memory NAM engine supporting official Architecture 2 (A2-Lite, 23L x 3ch)
/// and legacy `4ch`/`8ch x <=6L` WaveNet (`OPNM` v1/v2/v3).
#[repr(C, align(32))]
pub struct NamA2LiteEngine {
    pub loaded: bool,
    pub is_a2_lite: bool,
    pub active_channels: u8,
    pub active_layers: u8,
    pub activation: u8,
    pub calib_flags: u8,
    pub head_dilation: u8,
    pub sample_rate: u32,
    pub input_gain: f32,
    pub output_gain: f32,
    pub head_scale: f32,
    pub head_bias: f32,
    pub input_level_dbu: f32,
    pub output_level_dbu: f32,
    pub loudness_db: f32,
    pub weight_crc32: u32,
    pub dc_offset_estimate: f32,

    pub rechannel_w: [f32; NAM_MAX_CHANNELS],
    pub layers: [NamLayer; NAM_MAX_LAYERS],

    /// Packed tap-major A2-Lite weights (`1871` floats) mirroring `nam_a2lite_weights_t`.
    a2_weights: [f32; A2_LITE_WEIGHT_COUNT],
    a2_wp: [u16; A2_LITE_LAYERS],
    a2_hbuf: [f32; A2_HBUF_FLOATS],

    /// Shared causal ring buffer (`111.3 KiB`): holds all 23 mirror ring buffers for A2-Lite,
    /// or `[[f32; 4]; NAM_HIST_LEN * 2]; 6` (`36 KiB`) for legacy v1/v2 WaveNet.
    ring_buf: [f32; A2_RB_FLOATS],
    #[allow(dead_code)]
    pre_lp: f32,
    dc_block_x: f32,
    dc_block_y: f32,
    pub prewarmed: bool,
    idle_dc_raw: f32,
    dc_reseed_pending: bool,
    pub prewarm_rem: u16,
    prewarm_drive: f32,
    prewarm_level: f32,
}

impl Default for NamA2LiteEngine {
    fn default() -> Self {
        let mut n = Self::zeroed();
        n.load_clean_tube_default();
        n
    }
}

impl NamA2LiteEngine {
    /// All-zero `const` constructor for `.ocram_bss` placement.
    pub const fn zeroed() -> Self {
        Self {
            loaded: false,
            is_a2_lite: false,
            active_channels: 0,
            active_layers: 0,
            activation: 0,
            calib_flags: 0,
            head_dilation: 1,
            sample_rate: 48_000,
            input_gain: 1.0,
            output_gain: 1.0,
            head_scale: 1.0,
            head_bias: 0.0,
            input_level_dbu: 12.0,
            output_level_dbu: 0.0,
            loudness_db: -18.0,
            weight_crc32: 0,
            dc_offset_estimate: 0.0,
            rechannel_w: [0.0; NAM_MAX_CHANNELS],
            layers: [NamLayer::zeroed(); NAM_MAX_LAYERS],
            a2_weights: [0.0; A2_LITE_WEIGHT_COUNT],
            a2_wp: [0; A2_LITE_LAYERS],
            a2_hbuf: [0.0; A2_HBUF_FLOATS],
            ring_buf: [0.0; A2_RB_FLOATS],
            pre_lp: 0.0,
            dc_block_x: 0.0,
            dc_block_y: 0.0,
            prewarmed: false,
            idle_dc_raw: 0.0,
            dc_reseed_pending: false,
            prewarm_rem: 0,
            prewarm_drive: 50.0,
            prewarm_level: 50.0,
        }
    }

    pub fn clear_state(&mut self) {
        self.ring_buf.fill(0.0);
        self.a2_wp = [0; A2_LITE_LAYERS];
        self.a2_hbuf.fill(0.0);
        self.pre_lp = 0.0;
        self.dc_block_x = 0.0;
        self.dc_block_y = 0.0;
        self.dc_offset_estimate = 0.0;
        self.prewarmed = false;
        self.idle_dc_raw = 0.0;
        self.dc_reseed_pending = false;
        self.prewarm_rem = 0;
    }

    /// Resets DSP filter state and runs exact WaveNet receptive-field prewarm (`#300`) when loaded.
    pub fn reset(&mut self) {
        self.clear_state();
        if self.loaded && self.is_a2_lite {
            self.prewarm_a2_lite();
        }
    }

    fn reset_params_in_place(&mut self) {
        self.loaded = false;
        self.is_a2_lite = false;
        self.active_channels = 0;
        self.active_layers = 0;
        self.activation = 0;
        self.calib_flags = 0;
        self.head_dilation = 1;
        self.sample_rate = 48_000;
        self.input_gain = 1.0;
        self.output_gain = 1.0;
        self.head_scale = 1.0;
        self.head_bias = 0.0;
        self.input_level_dbu = 12.0;
        self.output_level_dbu = 0.0;
        self.loudness_db = -18.0;
        self.weight_crc32 = 0;
        self.rechannel_w = [0.0; NAM_MAX_CHANNELS];
        self.a2_weights.fill(0.0);
        for l in &mut self.layers {
            *l = NamLayer::zeroed();
        }
        self.clear_state();
    }

    /// Calibrates `(input_gain, output_gain)` from `.nam` metadata (`input_level_dbu`,
    /// `output_level_dbu`, `loudness` dBFS) against GP-150 `+12 dBu` full-scale and `-18 dBFS` nominal RMS.
    pub fn calibrate_a2_gains(
        in_dbu: Option<f32>,
        out_dbu: Option<f32>,
        loudness_db: Option<f32>,
    ) -> (f32, f32) {
        let in_gain = in_dbu
            .filter(|v| v.is_finite())
            .map(|dbu| crate::dsp::exp10_db(12.0 - dbu).clamp(0.0625, 16.0))
            .unwrap_or(1.0);
        let out_gain = if let Some(loud) = loudness_db.filter(|v| v.is_finite()) {
            crate::dsp::exp10_db(-18.0 - loud).clamp(0.0625, 16.0)
        } else if let Some(odbu) = out_dbu.filter(|v| v.is_finite()) {
            crate::dsp::exp10_db(odbu - 12.0).clamp(0.0625, 16.0)
        } else {
            1.0
        };
        (in_gain, out_gain)
    }

    /// Runtime calibration multipliers for arbitrary hardware `In Cal (dBu)`, `Out Cal (dBu)`,
    /// and optional `-18 dBFS` loudness normalization (`±24 dB` clamped; unity when `norm_on == false`).
    #[inline]
    pub fn calibration_scales(&self, hw_in_dbu: f32, hw_out_dbu: f32, norm_on: bool) -> (f32, f32) {
        let hw_in = if hw_in_dbu.is_finite() { hw_in_dbu.clamp(-20.0, 24.0) } else { 12.0 };
        let hw_out = if hw_out_dbu.is_finite() { hw_out_dbu.clamp(-20.0, 24.0) } else { 0.0 };
        let in_cal = if (self.calib_flags & 1) != 0 {
            crate::dsp::exp10_db(hw_in - self.input_level_dbu).clamp(0.0625, 16.0)
        } else {
            (self.input_gain * crate::dsp::exp10_db(hw_in - 12.0)).clamp(0.0625, 16.0)
        };
        let out_cal = if norm_on {
            if (self.calib_flags & 4) != 0 {
                crate::dsp::exp10_db(-18.0 - self.loudness_db).clamp(0.0625, 16.0)
            } else if (self.calib_flags & 2) != 0 && hw_out.abs() >= 1e-4 {
                crate::dsp::exp10_db(self.output_level_dbu - hw_out).clamp(0.0625, 16.0)
            } else if (self.calib_flags & 2) != 0 {
                // `output_level_dbu` without `loudness` and uncalibrated `hw_out == 0.0`:
                // keep unity (matches NeuralAmpModelerCore Normalize behavior when loudness is absent).
                1.0
            } else {
                (self.output_gain * crate::dsp::exp10_db(-hw_out)).clamp(0.0625, 16.0)
            }
        } else if hw_out.abs() < 1e-4 {
            1.0
        } else if (self.calib_flags & 2) != 0 {
            crate::dsp::exp10_db(self.output_level_dbu - hw_out).clamp(0.0625, 16.0)
        } else {
            crate::dsp::exp10_db(-hw_out).clamp(0.0625, 16.0)
        };
        (in_cal, out_cal)
    }

    #[inline]
    pub fn a2_prewarm_samples(&self) -> usize {
        let hd = (self.head_dilation as usize).clamp(1, A2_LITE_MAX_HEAD_DILATION);
        NAM_A2LITE_PREWARM_SAMPLES + (hd - 1) * (A2_LITE_HEAD_K - 1)
    }

    /// Loads a calibrated clean-to-overdrive tube WaveNet default (`C=4, L=2`, calibrated to `-18 dBFS` nominal RMS).
    pub fn load_clean_tube_default(&mut self) {
        self.reset_params_in_place();
        self.loaded = true;
        self.active_channels = 4;
        self.active_layers = 2;
        self.activation = NamActivation::Tanh as u8;
        self.sample_rate = 48_000;
        self.input_gain = 1.6;
        self.output_gain = 0.72;
        self.head_scale = 0.85;
        self.head_bias = 0.0;
        self.rechannel_w[0..4].copy_from_slice(&[1.15, 0.75, -0.65, 0.90]);

        let dils = [1u16, 2, 4, 8, 16, 32];
        for (li, l) in self.layers.iter_mut().enumerate() {
            l.dilation = dils[li];
            for ch in 0..4 {
                l.conv_w[ch][2][ch] = 0.92;
                l.conv_w[ch][1][ch] = 0.18;
                l.conv_w[ch][0][ch] = -0.06;
                l.res_w[ch][ch] = 0.62;
                l.head_w[ch] = if ch % 2 == 0 { 0.42 } else { 0.24 };
            }
            l.input_mixin_w[0..4].copy_from_slice(&[0.22, 0.12, -0.10, 0.16]);
        }
    }

    /// Shared zero-stack-allocation A2-Lite loader reading canonical weights through `weight_at(idx)`.
    #[allow(clippy::too_many_arguments)]
    fn load_a2_lite_raw_weights_with(
        &mut self,
        weight_at: impl FnMut(usize) -> f32,
        sample_rate: u32,
        input_gain: f32,
        output_gain: f32,
        input_level_dbu: Option<f32>,
        output_level_dbu: Option<f32>,
        loudness_db: Option<f32>,
        run_prewarm: bool,
    ) -> Result<(), &'static str> {
        self.load_a2_lite_raw_weights_with_head_dilation(
            weight_at,
            sample_rate,
            input_gain,
            output_gain,
            input_level_dbu,
            output_level_dbu,
            loudness_db,
            1,
            run_prewarm,
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn load_a2_lite_raw_weights_with_head_dilation(
        &mut self,
        mut weight_at: impl FnMut(usize) -> f32,
        sample_rate: u32,
        input_gain: f32,
        output_gain: f32,
        input_level_dbu: Option<f32>,
        output_level_dbu: Option<f32>,
        loudness_db: Option<f32>,
        head_dilation: u8,
        run_prewarm: bool,
    ) -> Result<(), &'static str> {
        // #315 parity: reject non-finite weights before mutating active engine state.
        for i in 0..A2_LITE_WEIGHT_COUNT {
            if !weight_at(i).is_finite() {
                return Err("non-finite weight in A2-Lite model");
            }
        }
        self.reset_params_in_place();
        self.loaded = true;
        self.is_a2_lite = true;
        self.active_channels = A2_LITE_CHANNELS as u8;
        self.active_layers = A2_LITE_LAYERS as u8;
        self.activation = NamActivation::LeakyRelu as u8;
        self.head_dilation = head_dilation.clamp(1, A2_LITE_MAX_HEAD_DILATION as u8);
        self.sample_rate = if sample_rate >= 8_000 { sample_rate } else { 48_000 };
        let (cal_in, cal_out) = Self::calibrate_a2_gains(input_level_dbu, output_level_dbu, loudness_db);
        let in_is_default = (input_gain - 1.0).abs() < 1e-4;
        let out_is_default = (output_gain - 1.0).abs() < 1e-4;
        self.input_gain = if in_is_default && input_level_dbu.is_some() {
            cal_in
        } else {
            finite_or(input_gain, cal_in)
        };
        self.output_gain = if out_is_default && (loudness_db.is_some() || output_level_dbu.is_some()) {
            cal_out
        } else {
            finite_or(output_gain, cal_out)
        };
        let mut cflags = 0u8;
        if let Some(v) = input_level_dbu {
            self.input_level_dbu = finite_or(v, 12.0);
            cflags |= 1;
        }
        if let Some(v) = output_level_dbu {
            self.output_level_dbu = finite_or(v, 0.0);
            cflags |= 2;
        }
        if let Some(v) = loudness_db {
            self.loudness_db = finite_or(v, -18.0);
            cflags |= 4;
        }
        self.calib_flags = cflags;

        // Compute IEEE CRC32 over canonical 1871 LE float bytes before tap-major repacking.
        let mut crc = 0xFFFF_FFFFu32;
        for i in 0..A2_LITE_WEIGHT_COUNT {
            let w = weight_at(i);
            let clean = if w.is_finite() { w } else { 0.0 };
            for b in clean.to_le_bytes() {
                crc ^= b as u32;
                for _ in 0..8 {
                    crc = if (crc & 1) != 0 { (crc >> 1) ^ 0xEDB8_8320 } else { crc >> 1 };
                }
            }
        }
        self.weight_crc32 = !crc;

        // Pack into `nam_a2lite_load_weights` layout inside `a2_weights[0..1871]`.
        let mut pos = 0usize;
        pack_conv_fn(&mut self.a2_weights[0..3], &mut weight_at, &mut pos, 1, 3, 1);
        for l_idx in 0..A2_LITE_LAYERS {
            let k = A2_LITE_KERNELS[l_idx] as usize;
            let base = A2_W_OFFSETS[l_idx];
            let conv_len = k * 9;
            pack_conv_fn(&mut self.a2_weights[base..base + conv_len], &mut weight_at, &mut pos, 3, 3, k);
            pack_copy_fn(&mut self.a2_weights[base + conv_len..base + conv_len + 3], &mut weight_at, &mut pos, 3);
            pack_conv_fn(&mut self.a2_weights[base + conv_len + 3..base + conv_len + 6], &mut weight_at, &mut pos, 1, 3, 1);
            pack_conv_fn(&mut self.a2_weights[base + conv_len + 6..base + conv_len + 15], &mut weight_at, &mut pos, 3, 3, 1);
            pack_copy_fn(&mut self.a2_weights[base + conv_len + 15..base + conv_len + 18], &mut weight_at, &mut pos, 3);
        }
        pack_conv_fn(&mut self.a2_weights[A2_HEAD_W_OFF..A2_HEAD_W_OFF + 48], &mut weight_at, &mut pos, 3, 1, 16);
        pack_copy_fn(&mut self.a2_weights[A2_HEAD_B_OFF..A2_HEAD_B_OFF + 1], &mut weight_at, &mut pos, 1);
        let hs = finite_or(weight_at(pos), 1.0);
        self.a2_weights[A2_HEAD_SCALE_OFF] = hs;
        self.head_scale = hs;
        self.head_bias = self.a2_weights[A2_HEAD_B_OFF] * hs;
        self.rechannel_w[0..3].copy_from_slice(&self.a2_weights[0..3]);

        if run_prewarm {
            self.prewarm_a2_lite();
        } else {
            self.clear_state();
            self.prewarmed = false;
            self.prewarm_rem = self.a2_prewarm_samples() as u16;
        }
        Ok(())
    }

    /// Loads A2-Lite weights with an explicit head convolution dilation (`1..=8`).
    #[allow(clippy::too_many_arguments)]
    pub fn load_a2_lite_raw_weights_dilated(
        &mut self,
        weights: &[f32],
        sample_rate: u32,
        input_gain: f32,
        output_gain: f32,
        input_level_dbu: Option<f32>,
        output_level_dbu: Option<f32>,
        loudness_db: Option<f32>,
        head_dilation: u8,
    ) -> Result<(), &'static str> {
        if weights.len() != A2_LITE_WEIGHT_COUNT {
            return Err("invalid A2-Lite weight count (expected 1871)");
        }
        self.load_a2_lite_raw_weights_with_head_dilation(
            |i| weights[i],
            sample_rate,
            input_gain,
            output_gain,
            input_level_dbu,
            output_level_dbu,
            loudness_db,
            head_dilation,
            true,
        )
    }

    /// Packs and loads official NAM A2-Lite weights (`1871` floats in NeuralAmpModelerCore order),
    /// then executes `NAM_A2LITE_PREWARM_SAMPLES = 6347` silence prewarm so output starts transient-free.
    #[allow(clippy::too_many_arguments)]
    pub fn load_a2_lite_raw_weights(
        &mut self,
        weights: &[f32],
        sample_rate: u32,
        input_gain: f32,
        output_gain: f32,
        input_level_dbu: Option<f32>,
        output_level_dbu: Option<f32>,
        loudness_db: Option<f32>,
    ) -> Result<(), &'static str> {
        if weights.len() != A2_LITE_WEIGHT_COUNT {
            return Err("invalid A2-Lite weight count (expected 1871)");
        }
        self.load_a2_lite_raw_weights_with(
            |i| weights[i],
            sample_rate,
            input_gain,
            output_gain,
            input_level_dbu,
            output_level_dbu,
            loudness_db,
            true,
        )
    }

    /// Loads Official A2-Lite weights without running synchronous prewarm so firmware can drive
    /// chunked non-blocking prewarm with audio IRQs enabled.
    #[allow(clippy::too_many_arguments)]
    pub fn load_a2_lite_raw_weights_deferred(
        &mut self,
        weights: &[f32],
        sample_rate: u32,
        input_gain: f32,
        output_gain: f32,
        input_level_dbu: Option<f32>,
        output_level_dbu: Option<f32>,
        loudness_db: Option<f32>,
    ) -> Result<(), &'static str> {
        if weights.len() != A2_LITE_WEIGHT_COUNT {
            return Err("invalid A2-Lite weight count (expected 1871)");
        }
        self.load_a2_lite_raw_weights_with(
            |i| weights[i],
            sample_rate,
            input_gain,
            output_gain,
            input_level_dbu,
            output_level_dbu,
            loudness_db,
            false,
        )
    }

    #[inline]
    pub fn compute_knob_scales(&self, input_db: f32, output_db: f32) -> (f32, f32) {
        let in_db = if input_db.is_finite() { input_db.clamp(-20.0, 20.0) } else { 0.0 };
        let out_db = if output_db.is_finite() { output_db.clamp(-40.0, 40.0) } else { 0.0 };
        let in_mult = exp2_approx(in_db * 0.166_096_4);
        let out_mult = exp2_approx(out_db * 0.166_096_4);
        (self.input_gain * in_mult, self.output_gain * out_mult)
    }

    /// Starts non-blocking chunked zero-input receptive-field prewarm for the active `(input_db, output_db)` knobs.
    pub fn begin_async_prewarm(&mut self, input_db: f32, output_db: f32) {
        self.clear_state();
        self.prewarm_drive = if input_db.is_finite() { input_db.clamp(-20.0, 20.0) } else { 0.0 };
        self.prewarm_level = if output_db.is_finite() { output_db.clamp(-40.0, 40.0) } else { 0.0 };
        if !self.loaded {
            self.prewarmed = true;
            self.prewarm_rem = 0;
            return;
        }
        self.prewarm_rem = if self.is_a2_lite {
            self.a2_prewarm_samples() as u16
        } else {
            512
        };
    }

    /// Advances non-blocking zero-input prewarm by up to `max_samples` samples; returns `true` when complete.
    pub fn step_async_prewarm(&mut self, max_samples: usize) -> bool {
        if !self.loaded {
            self.prewarmed = true;
            self.prewarm_rem = 0;
            return true;
        }
        if self.prewarmed && self.prewarm_rem == 0 {
            return true;
        }
        let (in_scale, _out_scale) =
            self.compute_knob_scales(self.prewarm_drive, self.prewarm_level);
        let mut budget = max_samples.max(NAM_BLOCK_MAX);
        let mut buf = [0.0f32; NAM_BLOCK_MAX];
        let mut last_raw = self.idle_dc_raw;

        while self.prewarm_rem > 0 && budget > 0 {
            let n = (self.prewarm_rem as usize).min(NAM_BLOCK_MAX).min(budget);
            buf[..n].fill(0.0);
            if self.is_a2_lite {
                self.process_chunk_a2_lite_raw(&mut buf[..n], in_scale, 1.0, false);
                last_raw = buf[n - 1];
            } else {
                let layers_n = (self.active_layers as usize).clamp(1, NAM_MAX_LAYERS);
                let chans_n = (self.active_channels as usize).clamp(1, NAM_MAX_CHANNELS);
                let act_fn = NamActivation::from_u8(self.activation);
                if chans_n <= 4 {
                    self.process_chunk_ch4(&mut buf[..n], layers_n, chans_n, act_fn, in_scale, 1.0);
                } else {
                    self.process_chunk_ch8(&mut buf[..n], layers_n, chans_n, act_fn, in_scale, 1.0);
                }
                last_raw = self.dc_block_x;
            }
            self.prewarm_rem -= n as u16;
            budget -= n;
        }

        if self.prewarm_rem == 0 {
            if self.is_a2_lite {
                // Final steady-state probe at exact `in_scale` with `out_scale=1.0` so 1st live sample has 0 DC step.
                let mut probe = [0.0f32; 16];
                self.process_chunk_a2_lite_raw(&mut probe, in_scale, 1.0, false);
                let steady = if probe[15].is_finite() { probe[15] } else { last_raw };
                self.idle_dc_raw = steady;
                self.dc_block_x = steady;
                self.dc_block_y = 0.0;
                self.dc_offset_estimate = steady;
                self.dc_reseed_pending = false;
            } else {
                self.dc_block_y = 0.0;
                self.dc_reseed_pending = false;
            }
            self.prewarmed = true;
            true
        } else {
            self.idle_dc_raw = last_raw;
            false
        }
    }

    /// Runs closed-form O(1) constant prewarm (`tone-3000/nam-a2-engine` `prewarm_constant`),
    /// propagating one sample `x` through rechannel, all 23 layers, and head history in <10 us.
    pub fn prewarm_a2_lite_constant(&mut self, x: f32) -> f32 {
        if !self.loaded || !self.is_a2_lite {
            return 0.0;
        }
        let hd = (self.head_dilation as usize).clamp(1, A2_LITE_MAX_HEAD_DILATION);
        let hist_f = (A2_LITE_HEAD_K - 1) * hd * A2_LITE_CHANNELS;
        let x_c = if x.is_finite() { x } else { 0.0 };

        let mut h = [
            self.a2_weights[0] * x_c,
            self.a2_weights[1] * x_c,
            self.a2_weights[2] * x_c,
        ];
        let mut head_acc = [0.0f32; 3];

        for l_idx in 0..A2_LITE_LAYERS {
            let cols = A2_RB_COLS[l_idx];
            let off = A2_RB_OFFSETS[l_idx];
            let total_cols = cols + NAM_BLOCK_MAX;
            let rb = &mut self.ring_buf[off..off + total_cols * 3];
            for col in 0..total_cols {
                let idx = col * 3;
                rb[idx] = h[0];
                rb[idx + 1] = h[1];
                rb[idx + 2] = h[2];
            }
            self.a2_wp[l_idx] = 0;

            let k = A2_LITE_KERNELS[l_idx] as usize;
            let base = A2_W_OFFSETS[l_idx];
            let cb_off = base + k * 9;
            let mx_off = cb_off + 3;
            let lw_off = mx_off + 3;
            let lb_off = lw_off + 9;

            let mut z = [
                self.a2_weights[cb_off] + self.a2_weights[mx_off] * x_c,
                self.a2_weights[cb_off + 1] + self.a2_weights[mx_off + 1] * x_c,
                self.a2_weights[cb_off + 2] + self.a2_weights[mx_off + 2] * x_c,
            ];
            for tap in 0..k {
                let tw = &self.a2_weights[base + tap * 9..base + tap * 9 + 9];
                for ic in 0..3 {
                    let hi = h[ic];
                    z[0] += hi * tw[ic * 3];
                    z[1] += hi * tw[ic * 3 + 1];
                    z[2] += hi * tw[ic * 3 + 2];
                }
            }
            let mut act = [0.0f32; 3];
            for i in 0..3 {
                act[i] = z[i].max(0.01 * z[i]);
                head_acc[i] += act[i];
            }
            let lw = &self.a2_weights[lw_off..lw_off + 9];
            let lb = &self.a2_weights[lb_off..lb_off + 3];
            for i in 0..3 {
                let mut r = lb[i];
                for j in 0..3 {
                    r += lw[j * 3 + i] * act[j];
                }
                h[i] += r;
            }
        }

        self.a2_hbuf[hist_f..].fill(0.0);
        for col in 0..(A2_LITE_HEAD_K - 1) * hd {
            let idx = col * 3;
            self.a2_hbuf[idx] = head_acc[0];
            self.a2_hbuf[idx + 1] = head_acc[1];
            self.a2_hbuf[idx + 2] = head_acc[2];
        }

        let head_w = &self.a2_weights[A2_HEAD_W_OFF..A2_HEAD_W_OFF + 48];
        let mut y = self.a2_weights[A2_HEAD_B_OFF];
        for tap in 0..A2_LITE_HEAD_K {
            let wk = &head_w[tap * 3..tap * 3 + 3];
            y += wk[0] * head_acc[0] + wk[1] * head_acc[1] + wk[2] * head_acc[2];
        }
        let steady_unscaled = y * self.a2_weights[A2_HEAD_SCALE_OFF];
        let steady = if steady_unscaled.is_finite() {
            steady_unscaled
        } else {
            0.0
        };
        self.idle_dc_raw = steady;
        self.dc_block_x = steady;
        self.dc_block_y = 0.0;
        self.dc_offset_estimate = steady;
        self.dc_reseed_pending = false;
        self.prewarm_rem = 0;
        self.prewarmed = true;
        steady
    }

    /// Instantaneously prewarms the active A2-Lite model for silence input (`x = 0.0`).
    pub fn prewarm_a2_lite_instant(&mut self) {
        if self.is_a2_lite && self.loaded {
            self.prewarm_a2_lite_constant(0.0);
        }
    }

    /// Prewarms the A2-Lite model to steady-state silence output using O(1) constant propagation.
    pub fn prewarm_a2_lite(&mut self) {
        if !self.is_a2_lite {
            return;
        }
        self.prewarm_a2_lite_constant(0.0);
        self.dc_reseed_pending = true;
    }

    /// Reconstructs raw NeuralAmpModelerCore C++ `set_weights_` 1871-float array from packed `a2_weights`.
    pub fn export_a2_lite_raw_weights(&self, dst: &mut [f32; A2_LITE_WEIGHT_COUNT]) {
        let mut pos = 0usize;
        unpack_conv(&self.a2_weights[0..3], dst, &mut pos, 1, 3, 1);
        for l_idx in 0..A2_LITE_LAYERS {
            let k = A2_LITE_KERNELS[l_idx] as usize;
            let base = A2_W_OFFSETS[l_idx];
            let conv_len = k * 9;
            unpack_conv(&self.a2_weights[base..base + conv_len], dst, &mut pos, 3, 3, k);
            unpack_copy(&self.a2_weights[base + conv_len..base + conv_len + 3], dst, &mut pos, 3);
            unpack_conv(&self.a2_weights[base + conv_len + 3..base + conv_len + 6], dst, &mut pos, 1, 3, 1);
            unpack_conv(&self.a2_weights[base + conv_len + 6..base + conv_len + 15], dst, &mut pos, 3, 3, 1);
            unpack_copy(&self.a2_weights[base + conv_len + 15..base + conv_len + 18], dst, &mut pos, 3);
        }
        unpack_conv(&self.a2_weights[A2_HEAD_W_OFF..A2_HEAD_W_OFF + 48], dst, &mut pos, 3, 1, 16);
        unpack_copy(&self.a2_weights[A2_HEAD_B_OFF..A2_HEAD_B_OFF + 1], dst, &mut pos, 1);
        dst[pos] = self.a2_weights[A2_HEAD_SCALE_OFF];
    }

    /// Estimated percentage of GP-150 600 MHz Cortex-M7F cycles used by this NAM model.
    pub fn estimated_cpu_pct(&self) -> f32 {
        if !self.loaded || self.active_layers == 0 || self.active_channels == 0 {
            return 0.0;
        }
        if self.is_a2_lite {
            // T=6 / T=12 register-tiled ITCM FPv5-SP kernels (~18.5% load)
            return 18.5;
        }
        let ch = (self.active_channels as f32).clamp(1.0, NAM_MAX_CHANNELS as f32);
        let ly = (self.active_layers as f32).clamp(1.0, NAM_MAX_LAYERS as f32);
        if self.active_channels <= 4 {
            0.6 + ly * (ch * ch) * 0.095
        } else {
            0.8 + ly * (ch * ch) * 0.068
        }
    }

    /// Serializes the active model into `OPNM` v3 (A2-Lite, exact `f32`) or `OPNM` v2 (legacy `<=6L`).
    pub fn encode_opnm(&self, out: &mut [u8; OPNM_WIRE_LEN]) {
        out.fill(0);
        if self.is_a2_lite {
            out[0..4].copy_from_slice(&OPNM_MAGIC);
            out[4..6].copy_from_slice(&OPNM_VERSION_V3.to_le_bytes());
            out[6] = A2_LITE_CHANNELS as u8;
            out[7] = A2_LITE_LAYERS as u8;
            out[8] = NamActivation::LeakyRelu as u8;
            out[9] = 1; // A2Lite23
            out[10] = self.head_dilation.clamp(1, A2_LITE_MAX_HEAD_DILATION as u8);
            out[12..16].copy_from_slice(&self.sample_rate.max(8_000).to_le_bytes());
            out[16..20].copy_from_slice(&self.input_gain.to_le_bytes());
            out[20..24].copy_from_slice(&self.output_gain.to_le_bytes());
            out[24..28].copy_from_slice(&self.head_scale.to_le_bytes());
            out[28..32].copy_from_slice(&self.head_bias.to_le_bytes());
            out[36..40].copy_from_slice(&self.input_level_dbu.to_le_bytes());
            out[40..44].copy_from_slice(&self.output_level_dbu.to_le_bytes());
            out[44..48].copy_from_slice(&self.loudness_db.to_le_bytes());
            out[48] = self.calib_flags;

            let mut raw = [0.0f32; A2_LITE_WEIGHT_COUNT];
            self.export_a2_lite_raw_weights(&mut raw);
            for (i, &w) in raw.iter().enumerate() {
                let off = OPNM_V3_HDR_LEN + i * 4;
                out[off..off + 4].copy_from_slice(&w.to_le_bytes());
            }
            let crc = ieee_crc32(&out[OPNM_V3_HDR_LEN..OPNM_V3_DATA_LEN]);
            out[32..36].copy_from_slice(&crc.to_le_bytes());
            return;
        }

        out[0..4].copy_from_slice(&OPNM_MAGIC);
        out[4..6].copy_from_slice(&OPNM_VERSION.to_le_bytes());
        out[6] = self.active_channels.clamp(1, NAM_MAX_CHANNELS as u8);
        out[7] = self.active_layers.clamp(1, NAM_MAX_LAYERS as u8);
        out[8] = self.activation;
        out[12..16].copy_from_slice(&self.sample_rate.max(8_000).to_le_bytes());
        out[16..20].copy_from_slice(&self.input_gain.to_le_bytes());
        out[20..24].copy_from_slice(&self.output_gain.to_le_bytes());
        out[24..28].copy_from_slice(&self.head_scale.to_le_bytes());
        out[28..32].copy_from_slice(&self.head_bias.to_le_bytes());
        for (i, l) in self.layers.iter().enumerate() {
            let off = 32 + i * 2;
            out[off..off + 2].copy_from_slice(&l.dilation.clamp(1, 63).to_le_bytes());
        }
        for (i, &w) in self.rechannel_w.iter().enumerate() {
            let off = 44 + i * 2;
            out[off..off + 2].copy_from_slice(&f32_to_q10(w).to_le_bytes());
        }

        let mut pos = OPNM_V2_HDR_LEN;
        for l in &self.layers {
            for oc in &l.conv_w {
                for tap in oc {
                    write_f32_as_q10(tap, out, &mut pos);
                }
            }
            write_f32_as_q10(&l.conv_b, out, &mut pos);
            write_f32_as_q10(&l.input_mixin_w, out, &mut pos);
            for oc in &l.res_w {
                write_f32_as_q10(oc, out, &mut pos);
            }
            write_f32_as_q10(&l.res_b, out, &mut pos);
            write_f32_as_q10(&l.head_w, out, &mut pos);
        }
    }

    /// Parses an `OPNM` v3 (A2-Lite), v2, or legacy v1 payload from storage or USB-MIDI.
    pub fn decode_opnm(&mut self, bytes: &[u8]) -> Result<(), &'static str> {
        self.decode_opnm_inner(bytes, true)
    }

    /// Parses an `OPNM` payload without running synchronous prewarm (for non-blocking bare-metal switching).
    pub fn decode_opnm_deferred(&mut self, bytes: &[u8]) -> Result<(), &'static str> {
        self.decode_opnm_inner(bytes, false)
    }

    fn decode_opnm_inner(&mut self, bytes: &[u8], run_prewarm: bool) -> Result<(), &'static str> {
        if bytes.len() < 8 || bytes[0..4] != OPNM_MAGIC {
            return Err("not an OPNM A2 Lite binary");
        }
        let ver = u16::from_le_bytes([bytes[4], bytes[5]]);
        if ver == OPNM_VERSION_V3 && bytes.len() >= OPNM_V3_DATA_LEN {
            return self.decode_opnm_v3(bytes, run_prewarm);
        }
        if ver == OPNM_VERSION && bytes.len() >= OPNM_V2_WIRE_LEN {
            return self.decode_opnm_v2(bytes);
        }
        if ver == OPNM_VERSION_V1 && bytes.len() >= OPNM_V1_WIRE_LEN {
            return self.decode_opnm_v1(bytes);
        }
        Err("unsupported or truncated OPNM payload")
    }

    fn decode_opnm_v3(&mut self, bytes: &[u8], run_prewarm: bool) -> Result<(), &'static str> {
        let expected_crc = u32::from_le_bytes([bytes[32], bytes[33], bytes[34], bytes[35]]);
        let actual_crc = ieee_crc32(&bytes[OPNM_V3_HDR_LEN..OPNM_V3_DATA_LEN]);
        if expected_crc != 0 && expected_crc != actual_crc {
            return Err("OPNM v3 weight CRC32 mismatch");
        }
        let sr = u32::from_le_bytes([bytes[12], bytes[13], bytes[14], bytes[15]]);
        let in_g = f32::from_le_bytes([bytes[16], bytes[17], bytes[18], bytes[19]]);
        let out_g = f32::from_le_bytes([bytes[20], bytes[21], bytes[22], bytes[23]]);
        let in_dbu = f32::from_le_bytes([bytes[36], bytes[37], bytes[38], bytes[39]]);
        let out_dbu = f32::from_le_bytes([bytes[40], bytes[41], bytes[42], bytes[43]]);
        let loud = f32::from_le_bytes([bytes[44], bytes[45], bytes[46], bytes[47]]);
        let cflags = bytes[48];
        let head_dilation = if bytes[10] == 0 {
            1
        } else {
            bytes[10].clamp(1, A2_LITE_MAX_HEAD_DILATION as u8)
        };

        self.load_a2_lite_raw_weights_with_head_dilation(
            |i| {
                let off = OPNM_V3_HDR_LEN + i * 4;
                f32::from_le_bytes([
                    bytes[off],
                    bytes[off + 1],
                    bytes[off + 2],
                    bytes[off + 3],
                ])
            },
            sr,
            in_g,
            out_g,
            ((cflags & 1) != 0).then_some(in_dbu),
            ((cflags & 2) != 0).then_some(out_dbu),
            ((cflags & 4) != 0).then_some(loud),
            head_dilation,
            run_prewarm,
        )
    }

    fn decode_opnm_v2(&mut self, bytes: &[u8]) -> Result<(), &'static str> {
        self.reset_params_in_place();
        self.loaded = true;
        self.active_channels = bytes[6].clamp(1, NAM_MAX_CHANNELS as u8);
        self.active_layers = bytes[7].clamp(1, NAM_MAX_LAYERS as u8);
        self.activation = bytes[8];
        let sr = u32::from_le_bytes([bytes[12], bytes[13], bytes[14], bytes[15]]);
        self.sample_rate = if sr >= 8_000 { sr } else { 48_000 };
        self.input_gain = finite_or(f32::from_le_bytes([bytes[16], bytes[17], bytes[18], bytes[19]]), 1.0);
        self.output_gain = finite_or(f32::from_le_bytes([bytes[20], bytes[21], bytes[22], bytes[23]]), 1.0);
        self.head_scale = finite_or(f32::from_le_bytes([bytes[24], bytes[25], bytes[26], bytes[27]]), 1.0);
        self.head_bias = finite_or(f32::from_le_bytes([bytes[28], bytes[29], bytes[30], bytes[31]]), 0.0);
        for (i, l) in self.layers.iter_mut().enumerate() {
            let off = 32 + i * 2;
            l.dilation = u16::from_le_bytes([bytes[off], bytes[off + 1]]).clamp(1, 63);
        }
        for (i, w) in self.rechannel_w.iter_mut().enumerate() {
            let off = 44 + i * 2;
            *w = q10_to_f32(i16::from_le_bytes([bytes[off], bytes[off + 1]]));
        }

        let mut pos = OPNM_V2_HDR_LEN;
        for l in &mut self.layers {
            for oc in &mut l.conv_w {
                for tap in oc {
                    read_q10_as_f32(bytes, &mut pos, tap);
                }
            }
            read_q10_as_f32(bytes, &mut pos, &mut l.conv_b);
            read_q10_as_f32(bytes, &mut pos, &mut l.input_mixin_w);
            for oc in &mut l.res_w {
                read_q10_as_f32(bytes, &mut pos, oc);
            }
            read_q10_as_f32(bytes, &mut pos, &mut l.res_b);
            read_q10_as_q10_slice(bytes, &mut pos, &mut l.head_w);
        }
        self.zero_unused_channels();
        self.weight_crc32 = ieee_crc32(&bytes[OPNM_V2_HDR_LEN..OPNM_V2_WIRE_LEN]);
        Ok(())
    }

    fn decode_opnm_v1(&mut self, bytes: &[u8]) -> Result<(), &'static str> {
        self.reset_params_in_place();
        self.loaded = true;
        self.active_channels = bytes[6].clamp(1, 8);
        self.active_layers = bytes[7].clamp(1, 4);
        self.activation = NamActivation::FastTanh as u8;
        self.sample_rate = 48_000;
        self.input_gain = i16::from_le_bytes([bytes[8], bytes[9]]) as f32 / 1024.0;
        self.output_gain = i16::from_le_bytes([bytes[10], bytes[11]]) as f32 / 1024.0;
        self.head_scale = 1.0;

        let mut pos = 32usize;
        read_q10_as_f32(bytes, &mut pos, &mut self.rechannel_w);
        pos += 16;
        let dils = [1u16, 2, 4, 8];
        for (li, d) in dils.iter().enumerate() {
            let l = &mut self.layers[li];
            l.dilation = *d;
            for oc in &mut l.conv_w {
                for tap in oc {
                    read_q10_as_f32(bytes, &mut pos, tap);
                }
            }
            read_q10_as_f32(bytes, &mut pos, &mut l.conv_b);
            for oc in &mut l.res_w {
                read_q10_as_f32(bytes, &mut pos, oc);
            }
        }
        let mut legacy_head = [0.0f32; 8];
        read_q10_as_f32(bytes, &mut pos, &mut legacy_head);
        for l in &mut self.layers[..self.active_layers as usize] {
            l.head_w = legacy_head;
        }
        self.head_bias = q10_to_f32(i16::from_le_bytes([bytes[pos], bytes[pos + 1]]));
        self.zero_unused_channels();
        Ok(())
    }

    fn zero_unused_channels(&mut self) {
        let ch = (self.active_channels as usize).clamp(1, NAM_MAX_CHANNELS);
        for c in ch..NAM_MAX_CHANNELS {
            self.rechannel_w[c] = 0.0;
        }
        for l in &mut self.layers {
            for oc in ch..NAM_MAX_CHANNELS {
                l.conv_w[oc] = [[0.0; NAM_MAX_CHANNELS]; 3];
                l.conv_b[oc] = 0.0;
                l.input_mixin_w[oc] = 0.0;
                l.res_w[oc] = [0.0; NAM_MAX_CHANNELS];
                l.res_b[oc] = 0.0;
                l.head_w[oc] = 0.0;
            }
            for oc in 0..ch {
                for tap in 0..3 {
                    for ic in ch..NAM_MAX_CHANNELS {
                        l.conv_w[oc][tap][ic] = 0.0;
                    }
                }
                for ic in ch..NAM_MAX_CHANNELS {
                    l.res_w[oc][ic] = 0.0;
                }
            }
        }
    }

    /// Evaluates the raw A2-Lite neural net directly (unity input/output, no extra DC filter or
    /// gain-knob overdrive) for exact numerical parity verification against `NeuralAmpModelerCore`.
    pub fn process_a2_lite_raw(&mut self, samples: &mut [f32]) {
        if !self.loaded || !self.is_a2_lite || samples.is_empty() {
            return;
        }
        for chunk in samples.chunks_mut(NAM_BLOCK_MAX) {
            self.process_chunk_a2_lite_raw(chunk, 1.0, 1.0, false);
        }
    }

    /// Runs WaveNet + 5 Hz DC blocker using an explicit pre-computed input scale factor.
    #[cfg_attr(target_os = "none", unsafe(link_section = ".text.itcm_dsp"))]
    pub fn process_block_with_scale(&mut self, samples: &mut [f32], in_scale: f32) {
        if !self.loaded || samples.is_empty() {
            return;
        }
        let scale = if in_scale.is_finite() { in_scale } else { 1.0 };
        if self.dc_reseed_pending {
            self.dc_block_x = self.idle_dc_raw;
            self.dc_block_y = 0.0;
            self.dc_offset_estimate = self.dc_block_x;
            self.dc_reseed_pending = false;
        }
        if self.is_a2_lite {
            for chunk in samples.chunks_mut(NAM_BLOCK_MAX) {
                self.process_chunk_a2_lite_raw(chunk, scale, 1.0, true);
            }
            return;
        }
        let layers_n = (self.active_layers as usize).clamp(1, NAM_MAX_LAYERS);
        let chans_n = (self.active_channels as usize).clamp(1, NAM_MAX_CHANNELS);
        let act_fn = NamActivation::from_u8(self.activation);
        for chunk in samples.chunks_mut(NAM_BLOCK_MAX) {
            if chans_n <= 4 {
                self.process_chunk_ch4(chunk, layers_n, chans_n, act_fn, scale, 1.0);
            } else {
                self.process_chunk_ch8(chunk, layers_n, chans_n, act_fn, scale, 1.0);
            }
        }
    }

    /// Runs WaveNet + 5 Hz DC blocker at unity Output scaling so external Tonestack + Output/Norm run downstream.
    #[cfg_attr(target_os = "none", unsafe(link_section = ".text.itcm_dsp"))]
    pub fn process_block_desktop(&mut self, samples: &mut [f32], input_db: f32) {
        if !self.loaded || samples.is_empty() {
            return;
        }
        let (in_scale, _) = self.compute_knob_scales(input_db, 0.0);
        self.process_block_with_scale(samples, in_scale);
    }

    /// Processes a block of guitar audio in-place through the active NAM model (`A2-Lite` or legacy `v1/v2`)
    /// with linear Input/Output dB gain + calibrated Norm scaling.
    #[cfg_attr(target_os = "none", unsafe(link_section = ".text.itcm_dsp"))]
    pub fn process_block(&mut self, samples: &mut [f32], input_db: f32, output_db: f32) {
        self.process_block_desktop(samples, input_db);
        let (_, out_scale) = self.compute_knob_scales(input_db, output_db);
        for s in samples.iter_mut() {
            *s *= out_scale;
        }
    }

    #[cfg_attr(target_os = "none", unsafe(link_section = ".text.itcm_dsp"))]
    #[inline(never)]
    fn process_chunk_a2_lite_raw(
        &mut self,
        chunk: &mut [f32],
        in_scale: f32,
        out_scale: f32,
        apply_dc_and_clamp: bool,
    ) {
        let nf = chunk.len().min(NAM_BLOCK_MAX);
        if nf == 0 {
            return;
        }

        let mut cond = AlignedBuf([0.0f32; NAM_BLOCK_MAX]);
        for s in 0..nf {
            // Safety: `nf = chunk.len().min(NAM_BLOCK_MAX)`, so `s < chunk.len()` and `s < NAM_BLOCK_MAX`.
            let c_in = unsafe { *chunk.get_unchecked(s) };
            let x_raw = if c_in.is_finite() { c_in } else { 0.0 };
            unsafe { *cond.0.get_unchecked_mut(s) = x_raw * in_scale };
        }

        // Sync active A2-Lite weights into 0-wait-state DTCM mirror once per model swap.
        #[cfg(target_os = "none")]
        let active_weights: &[f32; A2_LITE_WEIGHT_COUNT] = unsafe {
            let key = [
                self.weight_crc32,
                self.a2_weights[0].to_bits(),
                self.a2_weights[A2_HEAD_SCALE_OFF].to_bits(),
                (self as *const Self) as u32,
            ];
            let k_ptr = DTCM_A2_MIRROR.key.get();
            let d_ptr = &mut (*DTCM_A2_MIRROR.data.get()).weights;
            if *k_ptr != key {
                core::ptr::copy_nonoverlapping(
                    self.a2_weights.as_ptr(),
                    d_ptr.as_mut_ptr(),
                    A2_LITE_WEIGHT_COUNT,
                );
                *k_ptr = key;
            }
            d_ptr
        };
        #[cfg(not(target_os = "none"))]
        let active_weights: &[f32; A2_LITE_WEIGHT_COUNT] = &self.a2_weights;

        // Rechannel 1 -> 3 directly into layer 0's mirror ring buffer starting at wp0.
        let rw0 = active_weights[0];
        let rw1 = active_weights[1];
        let rw2 = active_weights[2];
        let cols0 = A2_RB_COLS[0];
        let off0 = A2_RB_OFFSETS[0];
        let mut col0 = self.a2_wp[0] as usize;
        if col0 >= cols0 {
            col0 %= cols0;
        }
        // Safety: `off0 == 0` and `(cols0 + NAM_BLOCK_MAX) * 3 <= A2_RB_FLOATS`.
        let rb0 = unsafe { self.ring_buf.get_unchecked_mut(off0..off0 + (cols0 + NAM_BLOCK_MAX) * 3) };
        for s in 0..nf {
            // Safety: `s < nf <= NAM_BLOCK_MAX` and `col0 < cols0` guarantees mirror indices `< rb0.len()`.
            let c = unsafe { *cond.0.get_unchecked(s) };
            let v0 = rw0 * c;
            let v1 = rw1 * c;
            let v2 = rw2 * c;
            let idx = col0 * 3;
            unsafe {
                *rb0.get_unchecked_mut(idx) = v0;
                *rb0.get_unchecked_mut(idx + 1) = v1;
                *rb0.get_unchecked_mut(idx + 2) = v2;
                if col0 < NAM_BLOCK_MAX {
                    let midx = (col0 + cols0) * 3;
                    *rb0.get_unchecked_mut(midx) = v0;
                    *rb0.get_unchecked_mut(midx + 1) = v1;
                    *rb0.get_unchecked_mut(midx + 2) = v2;
                }
            }
            col0 += 1;
            if col0 == cols0 {
                col0 = 0;
            }
        }

        // Accumulate all 23 layers' skip outputs in DTCM stack `head_cur`, then copy once into `a2_hbuf`.
        let hd = (self.head_dilation as usize).clamp(1, A2_LITE_MAX_HEAD_DILATION);
        let hist_f = (A2_LITE_HEAD_K - 1) * hd * A2_LITE_CHANNELS;
        let mut head_cur = AlignedBuf([0.0f32; NAM_BLOCK_MAX * 3]);
        let mut acc_buf = AlignedBuf([0.0f32; NAM_BLOCK_MAX * 3]);
        let mut act_buf = AlignedBuf([0.0f32; NAM_BLOCK_MAX * 3]);

        for l_idx in 0..A2_LITE_LAYERS {
            // Safety: `l_idx < A2_LITE_LAYERS`, and all table offsets fit `ring_buf`/`a2_weights`.
            let cols = unsafe { *A2_RB_COLS.get_unchecked(l_idx) };
            let mut wp = unsafe { *self.a2_wp.get_unchecked(l_idx) } as usize;
            if wp >= cols {
                wp %= cols;
            }
            let dil = unsafe { *A2_LITE_DILATIONS.get_unchecked(l_idx) } as usize;
            let w_off = unsafe { *A2_W_OFFSETS.get_unchecked(l_idx) };
            let next_wp = if l_idx + 1 < A2_LITE_LAYERS {
                unsafe { *self.a2_wp.get_unchecked(l_idx + 1) as usize }
            } else {
                0
            };

            let in_start = unsafe { *A2_RB_OFFSETS.get_unchecked(l_idx) };
            let in_len = (cols + NAM_BLOCK_MAX) * 3;
            let (in_rb, out_rb_cols): (&[f32], Option<(&mut [f32], usize, usize)>) =
                if l_idx + 1 < A2_LITE_LAYERS {
                    let out_start = unsafe { *A2_RB_OFFSETS.get_unchecked(l_idx + 1) };
                    let out_cols = unsafe { *A2_RB_COLS.get_unchecked(l_idx + 1) };
                    let out_len = (out_cols + NAM_BLOCK_MAX) * 3;
                    let nwp = if next_wp >= out_cols { next_wp % out_cols } else { next_wp };
                    // Layers are strictly ordered by offset so `in_start + in_len <= out_start`.
                    let (left_half, right_half) = unsafe { self.ring_buf.split_at_mut_unchecked(out_start) };
                    (
                        unsafe { left_half.get_unchecked(in_start..in_start + in_len) },
                        Some((unsafe { right_half.get_unchecked_mut(..out_len) }, out_cols, nwp)),
                    )
                } else {
                    (unsafe { self.ring_buf.get_unchecked(in_start..in_start + in_len) }, None)
                };

            let w_slice = unsafe { active_weights.get_unchecked(w_off..) };
            let cond_slice = unsafe { cond.0.get_unchecked(..nf) };
            let head_slice = unsafe { head_cur.0.get_unchecked_mut(..nf * 3) };
            if unsafe { *A2_LITE_KERNELS.get_unchecked(l_idx) } == 15 {
                a2lite_layer_run::<15>(
                    w_slice,
                    in_rb,
                    wp,
                    cols,
                    dil,
                    cond_slice,
                    head_slice,
                    &mut act_buf.0[..nf * 3],
                    &mut acc_buf.0[..nf * 3],
                    out_rb_cols,
                    nf,
                );
            } else {
                a2lite_layer_run::<6>(
                    w_slice,
                    in_rb,
                    wp,
                    cols,
                    dil,
                    cond_slice,
                    head_slice,
                    &mut act_buf.0[..nf * 3],
                    &mut acc_buf.0[..nf * 3],
                    out_rb_cols,
                    nf,
                );
            }
            let new_wp = wp + nf;
            unsafe {
                *self.a2_wp.get_unchecked_mut(l_idx) =
                    (if new_wp >= cols { new_wp - cols } else { new_wp }) as u16;
            }
        }

        // Copy DTCM skip accumulator once into history buffer before Conv1d head.
        unsafe {
            core::ptr::copy_nonoverlapping(
                head_cur.0.as_ptr(),
                self.a2_hbuf.as_mut_ptr().add(hist_f),
                nf * 3,
            );
        }

        // Multi-tap Conv1d head (`k=16`, dilation `hd`) directly into `chunk[..nf]` (#312 zero-copy) + slide history.
        let head_w = unsafe { active_weights.get_unchecked(A2_HEAD_W_OFF..A2_HEAD_W_OFF + 48) };
        let head_b = unsafe { *active_weights.get_unchecked(A2_HEAD_B_OFF) };
        let chunk_out = unsafe { chunk.get_unchecked_mut(..nf) };
        if hd == 1 {
            a2lite_head_k16(head_w, head_b, &self.a2_hbuf, chunk_out);
        } else {
            a2lite_head_k16_dilated(head_w, head_b, &self.a2_hbuf, hd, chunk_out);
        }
        // Safety: `nf * 3 + hist_f <= A2_HBUF_FLOATS`.
        unsafe {
            core::ptr::copy(self.a2_hbuf.as_ptr().add(nf * 3), self.a2_hbuf.as_mut_ptr(), hist_f);
        }

        let hs = unsafe { *active_weights.get_unchecked(A2_HEAD_SCALE_OFF) } * out_scale;
        if !apply_dc_and_clamp {
            for s in 0..nf {
                // Safety: `s < nf <= chunk.len().min(NAM_BLOCK_MAX)`.
                unsafe {
                    let p = chunk.get_unchecked_mut(s);
                    *p *= hs;
                }
            }
            return;
        }

        // Post-NAM 5 Hz 1-pole DC blocker (`R = 1 / (1 + 2*pi*5/48000)`) with hoisted registers.
        const DC_R: f32 = 0.999_345_95;
        let mut dc_x = self.dc_block_x;
        let mut dc_y = self.dc_block_y;
        let mut dc_est_acc = self.dc_offset_estimate;
        for s in 0..nf {
            // Safety: `s < nf <= chunk.len().min(NAM_BLOCK_MAX)`.
            let raw = unsafe { *chunk.get_unchecked(s) } * hs;
            let hp = fma_f32(DC_R, dc_y, raw - dc_x);
            dc_x = raw;
            dc_y = hp;
            dc_est_acc = fma_f32(0.001, raw - hp, dc_est_acc * 0.999);
            unsafe {
                *chunk.get_unchecked_mut(s) = hp;
            }
        }
        self.dc_block_x = if dc_x.is_finite() { dc_x } else { 0.0 };
        self.dc_block_y = if dc_y.is_finite() && dc_y.abs() >= 1e-20 { dc_y } else { 0.0 };
        self.dc_offset_estimate = if dc_est_acc.is_finite() { dc_est_acc } else { 0.0 };
    }

    #[allow(clippy::too_many_arguments)]
    #[inline(never)]
    fn process_chunk_ch4(
        &mut self,
        chunk: &mut [f32],
        layers_n: usize,
        chans_n: usize,
        act_fn: NamActivation,
        in_scale: f32,
        out_scale: f32,
    ) {
        let n = chunk.len();
        let mut x_in = [0.0f32; NAM_BLOCK_MAX];
        let mut skip_acc = [0.0f32; NAM_BLOCK_MAX];
        let mut cur_buf = [[0.0f32; 4]; NAM_BLOCK_MAX];
        let mut act_buf = [[0.0f32; 4]; NAM_BLOCK_MAX];
        let mut oc_buf0 = [0.0f32; NAM_BLOCK_MAX];
        let mut oc_buf1 = [0.0f32; NAM_BLOCK_MAX];

        for s in 0..n {
            let x_raw = if chunk[s].is_finite() { chunk[s] } else { 0.0 };
            let xi = x_raw * in_scale;
            x_in[s] = xi;
            for c in 0..chans_n {
                cur_buf[s][c] = xi * self.rechannel_w[c];
            }
        }

        for l_idx in 0..layers_n {
            let layer = &self.layers[l_idx];
            let d = (layer.dilation as usize).clamp(1, 63);
            let keep = 2 * d;
            // Safety: `ring_buf` has `27,825` `f32` >= `6 * 2 * 192 * 4 = 9,216` `f32`, 32-byte aligned.
            let hist_all: &mut [[[f32; 4]; NAM_HIST_LEN * 2]; NAM_MAX_LAYERS] =
                unsafe { &mut *self.ring_buf.as_mut_ptr().cast() };
            let hist4 = &mut hist_all[l_idx][..NAM_HIST_LEN];
            hist4[keep..keep + n].copy_from_slice(&cur_buf[..n]);

            let p0 = &hist4[0..n];
            let p1 = &hist4[d..d + n];
            let p2 = &hist4[keep..keep + n];

            let pairs = (chans_n + 1) >> 1;
            for pair in 0..pairs {
                let oc0 = pair * 2;
                let oc1 = oc0 + 1;
                let has_oc1 = oc1 < chans_n;

                let b0 = layer.conv_b[oc0];
                let mx0 = layer.input_mixin_w[oc0];
                let (b1, mx1) = if has_oc1 {
                    (layer.conv_b[oc1], layer.input_mixin_w[oc1])
                } else {
                    (0.0, 0.0)
                };
                for s in 0..n {
                    let x = x_in[s];
                    oc_buf0[s] = b0 + mx0 * x;
                    oc_buf1[s] = b1 + mx1 * x;
                }

                let mut w_pair = [[[0.0f32; 4]; 3]; 2];
                for tap in 0..3 {
                    for ic in 0..chans_n {
                        w_pair[0][tap][ic] = layer.conv_w[oc0][tap][ic];
                        if has_oc1 {
                            w_pair[1][tap][ic] = layer.conv_w[oc1][tap][ic];
                        }
                    }
                }

                nam_conv1d_ch4_2out_block(p0, p1, p2, &w_pair, &mut oc_buf0[..n], &mut oc_buf1[..n]);

                let hw0 = layer.head_w[oc0];
                let hw1 = if has_oc1 { layer.head_w[oc1] } else { 0.0 };
                match act_fn {
                    NamActivation::Tanh | NamActivation::FastTanh => {
                        nam_tanh_skip_ch4_block(&oc_buf0[..n], &mut act_buf[..n], oc0, &mut skip_acc[..n], hw0);
                        if has_oc1 {
                            nam_tanh_skip_ch4_block(&oc_buf1[..n], &mut act_buf[..n], oc1, &mut skip_acc[..n], hw1);
                        }
                    }
                    NamActivation::LeakyRelu => {
                        for s in 0..n {
                            let v0 = oc_buf0[s];
                            let a0 = if v0 >= 0.0 { v0 } else { 0.01 * v0 };
                            act_buf[s][oc0] = a0;
                            let mut sk = hw0 * a0;
                            if has_oc1 {
                                let v1 = oc_buf1[s];
                                let a1 = if v1 >= 0.0 { v1 } else { 0.01 * v1 };
                                act_buf[s][oc1] = a1;
                                sk += hw1 * a1;
                            }
                            skip_acc[s] += sk;
                        }
                    }
                    NamActivation::Silu => {
                        for s in 0..n {
                            let v0 = oc_buf0[s];
                            let a0 = 0.5 * v0 * (1.0 + lut_tanh(0.5 * v0));
                            act_buf[s][oc0] = a0;
                            let mut sk = hw0 * a0;
                            if has_oc1 {
                                let v1 = oc_buf1[s];
                                let a1 = 0.5 * v1 * (1.0 + lut_tanh(0.5 * v1));
                                act_buf[s][oc1] = a1;
                                sk += hw1 * a1;
                            }
                            skip_acc[s] += sk;
                        }
                    }
                }
            }

            if l_idx + 1 < layers_n {
                let mut rw = [[0.0f32; 4]; 4];
                let mut rb = [0.0f32; 4];
                for oc in 0..chans_n {
                    rb[oc] = layer.res_b[oc];
                    for ic in 0..chans_n {
                        rw[oc][ic] = layer.res_w[oc][ic];
                    }
                }
                nam_res1x1_ch4_4out_block(&act_buf[..n], &rw, &rb, &mut cur_buf[..n]);
            }

            hist4.copy_within(n..keep + n, 0);
        }

        self.finish_head_stage(&mut chunk[..n], &skip_acc[..n], out_scale);
    }

    #[allow(clippy::too_many_arguments)]
    #[inline(never)]
    fn process_chunk_ch8(
        &mut self,
        chunk: &mut [f32],
        layers_n: usize,
        _chans_n: usize,
        act_fn: NamActivation,
        in_scale: f32,
        out_scale: f32,
    ) {
        use core::mem::MaybeUninit;

        let n = chunk.len().min(NAM_BLOCK_MAX);
        if n == 0 {
            return;
        }
        let mut x_in_u: [MaybeUninit<f32>; NAM_BLOCK_MAX] = [const { MaybeUninit::uninit() }; NAM_BLOCK_MAX];
        let mut skip_acc = [0.0f32; NAM_BLOCK_MAX];
        let mut cur_u: [MaybeUninit<[f32; NAM_MAX_CHANNELS]>; NAM_BLOCK_MAX] =
            [const { MaybeUninit::uninit() }; NAM_BLOCK_MAX];
        let mut act_u: MaybeUninit<[[f32; NAM_MAX_CHANNELS]; NAM_BLOCK_MAX]> = MaybeUninit::uninit();
        let mut out4_u: MaybeUninit<[[f32; 4]; NAM_BLOCK_MAX]> = MaybeUninit::uninit();

        for s in 0..n {
            let x_raw = if chunk[s].is_finite() { chunk[s] } else { 0.0 };
            let xi = x_raw * in_scale;
            x_in_u[s].write(xi);
            let mut row = [0.0f32; NAM_MAX_CHANNELS];
            for (c, rw) in row.iter_mut().zip(self.rechannel_w.iter()) {
                *c = xi * *rw;
            }
            cur_u[s].write(row);
        }

        let x_in: &[f32] = unsafe { core::slice::from_raw_parts(x_in_u.as_ptr().cast(), n) };
        let cur_buf: &mut [[f32; NAM_MAX_CHANNELS]] =
            unsafe { core::slice::from_raw_parts_mut(cur_u.as_mut_ptr().cast(), n) };
        let out4: &mut [[f32; 4]] = unsafe { core::slice::from_raw_parts_mut(out4_u.as_mut_ptr().cast(), n) };
        let act_buf: &mut [[f32; NAM_MAX_CHANNELS]] =
            unsafe { core::slice::from_raw_parts_mut(act_u.as_mut_ptr().cast(), n) };

        for l_idx in 0..layers_n {
            let layer = &self.layers[l_idx];
            let d = (layer.dilation as usize).clamp(1, 63);
            let keep = 2 * d;
            let hist_all: &mut [[[f32; NAM_MAX_CHANNELS]; NAM_HIST_LEN]; NAM_MAX_LAYERS] =
                unsafe { &mut *self.ring_buf.as_mut_ptr().cast() };
            let hist8 = &mut hist_all[l_idx];
            hist8[keep..keep + n].copy_from_slice(cur_buf);

            let p0 = &hist8[0..n];
            let p1 = &hist8[d..d + n];
            let p2 = &*cur_buf;

            for oc_base in [0usize, 4usize] {
                let b4 = [layer.conv_b[oc_base], layer.conv_b[oc_base + 1], layer.conv_b[oc_base + 2], layer.conv_b[oc_base + 3]];
                let mx4 = [
                    layer.input_mixin_w[oc_base],
                    layer.input_mixin_w[oc_base + 1],
                    layer.input_mixin_w[oc_base + 2],
                    layer.input_mixin_w[oc_base + 3],
                ];
                nam_conv1d_ch8_4out_init_block(p0, x_in, &b4, &mx4, &layer.conv_w, oc_base, out4);
                nam_conv1d_ch8_4out_acc_block(p0, 4, &layer.conv_w, oc_base, 0, out4);
                nam_conv1d_ch8_4out_acc_block(p1, 0, &layer.conv_w, oc_base, 1, out4);
                nam_conv1d_ch8_4out_acc_block(p1, 4, &layer.conv_w, oc_base, 1, out4);
                nam_conv1d_ch8_4out_acc_block(p2, 0, &layer.conv_w, oc_base, 2, out4);
                nam_conv1d_ch8_4out_acc_block(p2, 4, &layer.conv_w, oc_base, 2, out4);

                match act_fn {
                    NamActivation::Tanh | NamActivation::FastTanh => {
                        let hw4 = [layer.head_w[oc_base], layer.head_w[oc_base + 1], layer.head_w[oc_base + 2], layer.head_w[oc_base + 3]];
                        nam_tanh_skip_ch8_4ch_block(out4, act_buf, oc_base, &mut skip_acc[..n], &hw4);
                    }
                    NamActivation::LeakyRelu => {
                        for s in 0..n {
                            let mut sk = skip_acc[s];
                            for k in 0..4 {
                                let oc = oc_base + k;
                                let v = out4[s][k];
                                let a = if v >= 0.0 { v } else { 0.01 * v };
                                act_buf[s][oc] = a;
                                sk += layer.head_w[oc] * a;
                            }
                            skip_acc[s] = sk;
                        }
                    }
                    NamActivation::Silu => {
                        for s in 0..n {
                            let mut sk = skip_acc[s];
                            for k in 0..4 {
                                let oc = oc_base + k;
                                let v = out4[s][k];
                                let a = 0.5 * v * (1.0 + lut_tanh(0.5 * v));
                                act_buf[s][oc] = a;
                                sk += layer.head_w[oc] * a;
                            }
                            skip_acc[s] = sk;
                        }
                    }
                }
            }

            if l_idx + 1 < layers_n {
                nam_res1x1_ch8_4out_block(act_buf, &layer.res_w, &layer.res_b, 0, cur_buf);
                nam_res1x1_ch8_4out_block(act_buf, &layer.res_w, &layer.res_b, 4, cur_buf);
            }

            hist8.copy_within(n..keep + n, 0);
        }

        self.finish_head_stage(&mut chunk[..n], &skip_acc[..n], out_scale);
    }

    #[cfg_attr(target_os = "none", unsafe(link_section = ".text.itcm_dsp"))]
    #[inline(always)]
    fn finish_head_stage(&mut self, chunk: &mut [f32], skip_acc: &[f32], out_scale: f32) {
        const DC_R: f32 = 0.999_345_95;
        let n = chunk.len().min(skip_acc.len());
        for s in 0..n {
            let raw = (skip_acc[s] * self.head_scale + self.head_bias) * out_scale;
            let hp = raw - self.dc_block_x + DC_R * self.dc_block_y;
            self.dc_block_x = raw;
            self.dc_block_y = if hp.is_finite() && hp.abs() >= 1e-20 { hp } else { 0.0 };
            let dc_est = raw - self.dc_block_y;
            if dc_est.is_finite() {
                self.dc_offset_estimate = self.dc_offset_estimate * 0.999 + dc_est * 0.001;
            }
            chunk[s] = self.dc_block_y;
        }
    }
}

/// Core 3-channel dilated causal WaveNet layer kernel (parameterized by `K` = 6 or 15).
/// Processes 4-frame register tiles across Cortex-M7F ITCM with mirror ring buffer indexing.
#[allow(clippy::too_many_arguments)]
#[cfg_attr(target_os = "none", unsafe(link_section = ".text.itcm_dsp"))]
#[inline(never)]
fn a2lite_layer_run<const K: usize>(
    w: &[f32],
    rb: &[f32],
    wp: usize,
    cols: usize,
    dil: usize,
    cond: &[f32],
    head: &mut [f32],
    act_buf: &mut [f32],
    acc_buf: &mut [f32],
    mut out_opt: Option<(&mut [f32], usize, usize)>,
    nf: usize,
) {
    let cb_off = K * 9;
    let mx_off = cb_off + 3;
    let lw_off = mx_off + 3;
    let lb_off = lw_off + 9;
    if cols == 0
        || wp >= cols
        || nf == 0
        || nf > NAM_BLOCK_MAX
        || w.len() < lb_off + 3
        || rb.len() < (cols + NAM_BLOCK_MAX) * 3
        || cond.len() < nf
        || head.len() < nf * 3
    {
        return;
    }

    let mut tap_col = [0usize; K];
    for k in 0..K {
        let lag = (K - 1 - k) * dil;
        let rem = if lag < cols { lag } else { lag % cols };
        // Safety: `k < K` and `cols > 0` checked above.
        unsafe {
            *tap_col.get_unchecked_mut(k) = if wp >= rem { wp - rem } else { wp + cols - rem };
        }
    }

    // Safety: `w.len() >= lb_off + 3` checked once at entry.
    let (cb, mx, lw, lb) = unsafe {
        (
            [
                *w.get_unchecked(cb_off),
                *w.get_unchecked(cb_off + 1),
                *w.get_unchecked(cb_off + 2),
            ],
            [
                *w.get_unchecked(mx_off),
                *w.get_unchecked(mx_off + 1),
                *w.get_unchecked(mx_off + 2),
            ],
            &*(w.as_ptr().add(lw_off) as *const [f32; 9]),
            [
                *w.get_unchecked(lb_off),
                *w.get_unchecked(lb_off + 1),
                *w.get_unchecked(lb_off + 2),
            ],
        )
    };

    let last_tap_col = unsafe { *tap_col.get_unchecked(K - 1) };
    let mut f = 0usize;

    let n_tiles = nf / 8;
    if n_tiles > 0 {
        let n_frames = n_tiles * 8;
        let n_floats = n_frames * 3;
        let mut tap_byte_offs = [0u32; K];
        for k in 0..K {
            unsafe {
                *tap_byte_offs.get_unchecked_mut(k) = (*tap_col.get_unchecked(k) * 12) as u32;
            }
        }
        let w_conv = unsafe { w.get_unchecked(..K * 9) };
        a2lite_conv_lrelu_head_tap_outer(
            w_conv,
            &cb,
            &mx,
            rb,
            &tap_byte_offs,
            cond,
            head,
            &mut act_buf[..n_floats],
            &mut acc_buf[..n_floats],
            n_tiles * 2,
        );
        if let Some((out_rb, out_cols, out_wp)) = out_opt.as_mut() {
            let ocols = *out_cols;
            let wp0 = *out_wp;
            if ocols > 0 && wp0 < ocols && out_rb.len() >= (ocols + NAM_BLOCK_MAX) * 3 {
                // Safety: `(last_tap_col + n_frames) <= cols + nf <= cols + NAM_BLOCK_MAX`.
                let rb_in = unsafe { rb.get_unchecked(last_tap_col * 3..) };
                if wp0 + n_frames <= ocols {
                    if wp0 + n_frames <= NAM_BLOCK_MAX {
                        let (left_half, right_half) = out_rb.split_at_mut((ocols + wp0) * 3);
                        a2lite_res3x3_tiles8(
                            rb_in,
                            &act_buf[..n_floats],
                            lw,
                            &lb,
                            &mut left_half[wp0 * 3..(wp0 + n_frames) * 3],
                            Some(&mut right_half[..n_floats]),
                            n_tiles,
                        );
                    } else if wp0 >= NAM_BLOCK_MAX {
                        a2lite_res3x3_tiles8(
                            rb_in,
                            &act_buf[..n_floats],
                            lw,
                            &lb,
                            &mut out_rb[wp0 * 3..(wp0 + n_frames) * 3],
                            None,
                            n_tiles,
                        );
                    } else {
                        let live_slice = &mut out_rb[wp0 * 3..(wp0 + n_frames) * 3];
                        a2lite_res3x3_tiles8(
                            rb_in,
                            &act_buf[..n_floats],
                            lw,
                            &lb,
                            live_slice,
                            None,
                            n_tiles,
                        );
                        let m = NAM_BLOCK_MAX - wp0;
                        unsafe {
                            core::ptr::copy_nonoverlapping(
                                out_rb.as_ptr().add(wp0 * 3),
                                out_rb.as_mut_ptr().add((ocols + wp0) * 3),
                                m * 3,
                            );
                        }
                    }
                } else {
                    a2lite_res3x3_tiles8(
                        rb_in,
                        &act_buf[..n_floats],
                        lw,
                        &lb,
                        &mut acc_buf[..n_floats],
                        None,
                        n_tiles,
                    );
                    let first = ocols - wp0;
                    let rem = n_frames - first;
                    unsafe {
                        core::ptr::copy_nonoverlapping(
                            acc_buf.as_ptr(),
                            out_rb.as_mut_ptr().add(wp0 * 3),
                            first * 3,
                        );
                        core::ptr::copy_nonoverlapping(
                            acc_buf.as_ptr().add(first * 3),
                            out_rb.as_mut_ptr(),
                            rem * 3,
                        );
                        if wp0 < NAM_BLOCK_MAX {
                            let m1 = first.min(NAM_BLOCK_MAX - wp0);
                            core::ptr::copy_nonoverlapping(
                                acc_buf.as_ptr(),
                                out_rb.as_mut_ptr().add((ocols + wp0) * 3),
                                m1 * 3,
                            );
                        }
                        let m2 = rem.min(NAM_BLOCK_MAX);
                        core::ptr::copy_nonoverlapping(
                            acc_buf.as_ptr().add(first * 3),
                            out_rb.as_mut_ptr().add(ocols * 3),
                            m2 * 3,
                        );
                    }
                }
            }
        }
        f = n_frames;
    }

    if f < nf {
        a2lite_layer_tail::<K>(
            w, rb, &tap_col, last_tap_col, &cb, &mx, lw, &lb, cond, head, out_opt, f, nf,
        );
    }
}

/// Cold scalar tail for non-quad frame remainders (`nf % 4 != 0`), kept in Flash to preserve ITCM & remove bounds checks.
#[allow(clippy::too_many_arguments)]
#[cold]
#[inline(never)]
fn a2lite_layer_tail<const K: usize>(
    w: &[f32],
    rb: &[f32],
    tap_col: &[usize; K],
    last_tap_col: usize,
    cb: &[f32; 3],
    mx: &[f32; 3],
    lw: &[f32; 9],
    lb: &[f32; 3],
    cond: &[f32],
    head: &mut [f32],
    mut out_opt: Option<(&mut [f32], usize, usize)>,
    mut f: usize,
    nf: usize,
) {
    while f < nf {
        let cf = cond[f];
        let mut a0 = fma_f32(mx[0], cf, cb[0]);
        let mut a1 = fma_f32(mx[1], cf, cb[1]);
        let mut a2 = fma_f32(mx[2], cf, cb[2]);
        let mut wk = 0usize;
        for &tc in tap_col {
            let base = (tc + f) * 3;
            for ic in 0..3 {
                let x = rb[base + ic];
                a0 = fma_f32(w[wk], x, a0);
                a1 = fma_f32(w[wk + 1], x, a1);
                a2 = fma_f32(w[wk + 2], x, a2);
                wk += 3;
            }
        }
        let act0 = a0.max(0.0) + 0.01 * a0.min(0.0);
        let act1 = a1.max(0.0) + 0.01 * a1.min(0.0);
        let act2 = a2.max(0.0) + 0.01 * a2.min(0.0);
        let h_off = f * 3;
        head[h_off] += act0;
        head[h_off + 1] += act1;
        head[h_off + 2] += act2;

        if let Some((out_rb, out_cols, out_wp)) = out_opt.as_mut() {
            let xin_base = (last_tap_col + f) * 3;
            let r0 = rb[xin_base] + lb[0] + fma_f32(lw[0], act0, fma_f32(lw[3], act1, lw[6] * act2));
            let r1 = rb[xin_base + 1] + lb[1] + fma_f32(lw[1], act0, fma_f32(lw[4], act1, lw[7] * act2));
            let r2 = rb[xin_base + 2] + lb[2] + fma_f32(lw[2], act0, fma_f32(lw[5], act1, lw[8] * act2));
            let mut oc = *out_wp + f;
            if oc >= *out_cols {
                oc -= *out_cols;
            }
            let idx = oc * 3;
            out_rb[idx] = r0;
            out_rb[idx + 1] = r1;
            out_rb[idx + 2] = r2;
            if oc < NAM_BLOCK_MAX {
                let midx = (oc + *out_cols) * 3;
                out_rb[midx] = r0;
                out_rb[midx + 1] = r1;
                out_rb[midx + 2] = r2;
            }
        }
        f += 1;
    }
}

/// 16-tap 3-to-1 causal Conv1d head stage for Official A2-Lite (`T=12` tiled + tail).
#[cfg_attr(target_os = "none", unsafe(link_section = ".text.itcm_dsp"))]
#[inline(never)]
fn a2lite_head_k16(hw: &[f32], hbias: f32, hbuf: &[f32], out: &mut [f32]) {
    let nf = out.len();
    let n_tiles12 = nf / 12;
    let mut f = n_tiles12 * 12;
    if n_tiles12 > 0 {
        a2lite_head_k16_tile12(hw, hbias, hbuf, out, n_tiles12);
    }
    while f < nf {
        let mut a0 = hbias;
        for k in 0..16 {
            let base = (f + k) * 3;
            let wk = &hw[k * 3..k * 3 + 3];
            a0 += wk[0] * hbuf[base] + wk[1] * hbuf[base + 1] + wk[2] * hbuf[base + 2];
        }
        out[f] = a0;
        f += 1;
    }
}

/// General dilated 16-tap 3-to-1 causal Conv1d head for A2-Lite models with `head_dilation > 1`.
#[inline(never)]
fn a2lite_head_k16_dilated(hw: &[f32], hbias: f32, hbuf: &[f32], hd: usize, out: &mut [f32]) {
    let nf = out.len();
    for f in 0..nf {
        let mut a0 = hbias;
        for k in 0..16 {
            let base = (f + k * hd) * 3;
            let wk = &hw[k * 3..k * 3 + 3];
            a0 += wk[0] * hbuf[base] + wk[1] * hbuf[base + 1] + wk[2] * hbuf[base + 2];
        }
        out[f] = a0;
    }
}

fn pack_conv_fn(
    dst: &mut [f32],
    src_at: &mut impl FnMut(usize) -> f32,
    pos: &mut usize,
    cin: usize,
    cout: usize,
    taps: usize,
) {
    let p0 = *pos;
    let mut idx = 0usize;
    for i in 0..cout {
        for j in 0..cin {
            for k in 0..taps {
                dst[(k * cin + j) * cout + i] = finite_or(src_at(p0 + idx), 0.0);
                idx += 1;
            }
        }
    }
    *pos = p0 + idx;
}

fn pack_copy_fn(
    dst: &mut [f32],
    src_at: &mut impl FnMut(usize) -> f32,
    pos: &mut usize,
    n: usize,
) {
    let p0 = *pos;
    for i in 0..n {
        dst[i] = finite_or(src_at(p0 + i), 0.0);
    }
    *pos = p0 + n;
}

fn unpack_conv(src: &[f32], dst: &mut [f32], pos: &mut usize, cin: usize, cout: usize, taps: usize) {
    let p0 = *pos;
    let mut idx = 0usize;
    for i in 0..cout {
        for j in 0..cin {
            for k in 0..taps {
                dst[p0 + idx] = src[(k * cin + j) * cout + i];
                idx += 1;
            }
        }
    }
    *pos = p0 + idx;
}

fn unpack_copy(src: &[f32], dst: &mut [f32], pos: &mut usize, n: usize) {
    let p0 = *pos;
    dst[p0..p0 + n].copy_from_slice(&src[..n]);
    *pos = p0 + n;
}

#[inline(always)]
fn exp2_approx(x: f32) -> f32 {
    let x = x.clamp(-24.0, 24.0);
    let i = if x >= 0.0 { x as i32 } else { (x as i32) - 1 };
    let f = x - i as f32;
    let p = 1.0
        + f * (core::f32::consts::LN_2
            + f * (0.240_226_5
                + f * (0.055_504_1 + f * (0.009_618_1 + f * (0.001_333_35 + f * 0.000_154_0)))));
    let bits = ((i + 127).clamp(1, 254) as u32) << 23;
    f32::from_bits(bits) * p
}

#[inline(always)]
fn f32_to_q10(v: f32) -> i16 {
    if !v.is_finite() {
        return 0;
    }
    let scaled = v * 1024.0;
    let rounded = if scaled >= 0.0 { scaled + 0.5 } else { scaled - 0.5 };
    rounded.clamp(-32_767.0, 32_767.0) as i16
}

#[inline(always)]
fn q10_to_f32(v: i16) -> f32 {
    (v as f32) * (1.0 / 1024.0)
}

#[inline(always)]
fn finite_or(v: f32, def: f32) -> f32 {
    if v.is_finite() { v } else { def }
}

fn write_f32_as_q10(src: &[f32], dst: &mut [u8], pos: &mut usize) {
    for &v in src {
        let q = f32_to_q10(v);
        dst[*pos..*pos + 2].copy_from_slice(&q.to_le_bytes());
        *pos += 2;
    }
}

fn read_q10_as_f32(src: &[u8], pos: &mut usize, dst: &mut [f32]) {
    for d in dst.iter_mut() {
        *d = q10_to_f32(i16::from_le_bytes([src[*pos], src[*pos + 1]]));
        *pos += 2;
    }
}

#[inline(always)]
fn read_q10_as_q10_slice(src: &[u8], pos: &mut usize, dst: &mut [f32]) {
    read_q10_as_f32(src, pos, dst);
}
