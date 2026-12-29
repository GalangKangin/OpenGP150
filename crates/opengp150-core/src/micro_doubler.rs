// SPDX-License-Identifier: GPL-3.0-only
// OpenGP150-Core — Pure self-contained Stereo Micro-Pitch Doubler (`MOD` model 8).
// Dual fractional delay lines (`L=+cents`, `R=-cents`) with 2-grain Hann crossfade splice.
// Delay ring buffers (`32 KiB`) live strictly in `.sdram_bss` on firmware, heap-boxed on host.

pub const MICRO_DOUBLER_BUF_LEN: usize = 4096; // 85.3 ms @ 48 kHz
const MICRO_DOUBLER_MASK: usize = MICRO_DOUBLER_BUF_LEN - 1;
const GRAIN_SAMPLES: f32 = 1024.0; // ~21.3 ms smooth Hann splice window

/// Large stereo delay storage placed in `.sdram_bss` (32 KiB).
#[repr(C, align(32))]
pub struct MicroDoublerBuf {
    pub l: [f32; MICRO_DOUBLER_BUF_LEN],
    pub r: [f32; MICRO_DOUBLER_BUF_LEN],
}

impl MicroDoublerBuf {
    pub const fn zeroed() -> Self {
        Self {
            l: [0.0; MICRO_DOUBLER_BUF_LEN],
            r: [0.0; MICRO_DOUBLER_BUF_LEN],
        }
    }

    pub fn clear(&mut self) {
        self.l.fill(0.0);
        self.r.fill(0.0);
    }
}

/// Compact runtime state for the Stereo Micro-Pitch Doubler (~48 B).
#[derive(Debug, Clone, Copy)]
pub struct MicroDoublerState {
    wp: usize,
    phase_l: f32,
    phase_r: f32,
    lp_l: f32,
    lp_r: f32,
}

impl Default for MicroDoublerState {
    fn default() -> Self {
        Self::new()
    }
}

impl MicroDoublerState {
    pub const fn new() -> Self {
        Self {
            wp: 0,
            phase_l: 0.0,
            phase_r: 0.5,
            lp_l: 0.0,
            lp_r: 0.0,
        }
    }

    pub fn reset(&mut self, buf: Option<&mut MicroDoublerBuf>) {
        self.wp = 0;
        self.phase_l = 0.0;
        self.phase_r = 0.5;
        self.lp_l = 0.0;
        self.lp_r = 0.0;
        if let Some(b) = buf {
            b.clear();
        }
    }

    #[inline(always)]
    fn read_linear(ring: &[f32; MICRO_DOUBLER_BUF_LEN], wp: usize, delay: f32) -> f32 {
        let d = delay.clamp(1.0, (MICRO_DOUBLER_BUF_LEN - 4) as f32);
        let d_i = d as usize;
        let frac = d - d_i as f32;
        let i0 = wp.wrapping_sub(d_i) & MICRO_DOUBLER_MASK;
        let i1 = i0.wrapping_sub(1) & MICRO_DOUBLER_MASK;
        ring[i0] + (ring[i1] - ring[i0]) * frac
    }

    #[inline(always)]
    fn hann_window(ph: f32) -> f32 {
        // Raised cosine Hann approximation using `fast_sin_pub` (zero libm)
        let s = crate::dsp::fast_sin_pub(if ph + 0.25 >= 1.0 { ph - 0.75 } else { ph + 0.25 });
        0.5 * (1.0 - s)
    }

    /// Processes a stereo block in-place.
    /// Params: `p[0]=Detune (0..35 cents, def 9)`, `p[1]=Spread (5..35 ms, def 18)`,
    /// `p[2]=Tone/HiCut (2..16 kHz, def 10000)`, `p[3]=Width (0..100, def 85)`,
    /// `p[4]=Mix (0..100, def 45)`, `p[5]=Level (0..100, 50=unity)`.
    #[allow(clippy::too_many_arguments)]
    pub fn process_block(
        &mut self,
        buf: &mut MicroDoublerBuf,
        left: &mut [f32],
        right: &mut [f32],
        p: &[f32],
        route: u8,
        fs: f32,
    ) {
        let n = left.len().min(right.len());
        let fs = if fs.is_finite() { fs.clamp(8_000.0, 192_000.0) } else { 48_000.0 };
        let p_at = |i: usize, def: f32| {
            p.get(i)
                .copied()
                .filter(|v| v.is_finite())
                .unwrap_or(def)
        };
        let cents = p_at(0, 9.0).clamp(0.0, 35.0);
        let spread_ms = p_at(1, 18.0).clamp(5.0, 35.0);
        let hicut_hz = p_at(2, 10_000.0).clamp(2000.0, 16_000.0);
        let out_stereo = p.get(crate::MOD_STEREO_PARAM_IDX).copied().unwrap_or(1.0) >= 0.5;
        let width = if !out_stereo {
            0.0
        } else {
            p_at(3, 85.0).clamp(0.0, 100.0) * 0.01
        };
        let mix = p_at(4, 45.0).clamp(0.0, 100.0) * 0.01;
        let lvl_gain = crate::dsp::exp10_db_pub((p_at(5, 50.0).clamp(0.0, 100.0) - 50.0) * 0.24);

        // 2^(cents/1200) ≈ 1 + ln(2)/1200 * cents for tiny micro-pitch offsets (<=0.02% error)
        let ratio_delta = (cents * 0.000_577_622_65).clamp(0.0, 0.025);
        // L shifts up (+cents -> phase decrements delay); R shifts down (-cents -> phase increments delay)
        let ph_inc = ratio_delta / GRAIN_SAMPLES;
        let base_l = (spread_ms * 0.001 * fs).clamp(200.0, 1800.0);
        // Asymmetric offset on R prevents hollow comb cancellation when summed to mono (`0.5*(L+R)`)
        let base_r = (base_l * 1.19 + 47.0).clamp(250.0, 2200.0);
        let lp_a = (2.0 * core::f32::consts::PI * hicut_hz / fs).clamp(0.05, 0.99);

        let mut wp = self.wp;
        let mut ph_l = self.phase_l;
        let mut ph_r = self.phase_r;
        let mut lp_l = self.lp_l;
        let mut lp_r = self.lp_r;

        for i in 0..n {
            let dry_l = if left[i].is_finite() { left[i] } else { 0.0 };
            let dry_r = if right[i].is_finite() { right[i] } else { 0.0 };
            buf.l[wp] = dry_l;
            buf.r[wp] = dry_r;

            // Left channel: +cents dual-grain overlap-add
            let ph_l2 = if ph_l + 0.5 >= 1.0 { ph_l - 0.5 } else { ph_l + 0.5 };
            let wl1 = Self::hann_window(ph_l);
            let wl2 = 1.0 - wl1;
            let yl = Self::read_linear(&buf.l, wp, base_l + ph_l * GRAIN_SAMPLES) * wl1
                + Self::read_linear(&buf.l, wp, base_l + ph_l2 * GRAIN_SAMPLES) * wl2;
            lp_l += lp_a * (yl - lp_l);

            // Right channel: -cents dual-grain overlap-add
            let ph_r2 = if ph_r + 0.5 >= 1.0 { ph_r - 0.5 } else { ph_r + 0.5 };
            let wr1 = Self::hann_window(ph_r);
            let wr2 = 1.0 - wr1;
            let yr = Self::read_linear(&buf.r, wp, base_r + ph_r * GRAIN_SAMPLES) * wr1
                + Self::read_linear(&buf.r, wp, base_r + ph_r2 * GRAIN_SAMPLES) * wr2;
            lp_r += lp_a * (yr - lp_r);

            // Advance phases in opposite directions for +cents / -cents stereo spread
            ph_l -= ph_inc;
            if ph_l < 0.0 {
                ph_l += 1.0;
            }
            ph_r += ph_inc;
            if ph_r >= 1.0 {
                ph_r -= 1.0;
            }

            // Mid/Side width scaling on wet doubler voices
            let mid = 0.5 * (lp_l + lp_r);
            let side = 0.5 * (lp_l - lp_r) * width;
            let wet_l = mid + side;
            let wet_r = mid - side;

            if route != 2 {
                left[i] = (dry_l * (1.0 - mix) + wet_l * mix) * lvl_gain;
            }
            if route != 1 {
                right[i] = (dry_r * (1.0 - mix) + wet_r * mix) * lvl_gain;
            }
            wp = (wp + 1) & MICRO_DOUBLER_MASK;
        }
        self.wp = wp;
        self.phase_l = ph_l;
        self.phase_r = ph_r;
        self.lp_l = if lp_l.is_finite() { lp_l } else { 0.0 };
        self.lp_r = if lp_r.is_finite() { lp_r } else { 0.0 };
    }
}
