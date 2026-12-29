// SPDX-License-Identifier: GPL-3.0-only
// OpenGP150-Core — Pure self-contained Acoustic Body / Piezo Simulator (`PRE` model 5).
// Uses dirty-parameter-hoisted cascaded biquads with zero per-sample trig/libm calls.

#[derive(Debug, Clone, Copy)]
struct BodyBiquad {
    b0: f32,
    b1: f32,
    b2: f32,
    a1: f32,
    a2: f32,
    z1: f32,
    z2: f32,
}

impl BodyBiquad {
    const fn identity() -> Self {
        Self {
            b0: 1.0,
            b1: 0.0,
            b2: 0.0,
            a1: 0.0,
            a2: 0.0,
            z1: 0.0,
            z2: 0.0,
        }
    }

    fn clear(&mut self) {
        self.z1 = 0.0;
        self.z2 = 0.0;
    }

    fn set_peaking(&mut self, freq_hz: f32, q: f32, gain_db: f32, fs: f32) {
        let fc = freq_hz.clamp(20.0, fs * 0.45);
        let q = q.clamp(0.3, 10.0);
        let a = crate::dsp::exp10_db_pub(gain_db * 0.5);
        let w0 = 2.0 * core::f32::consts::PI * fc / fs;
        let (sin_w, cos_w) = libm_sin_cos(w0);
        let alpha = sin_w / (2.0 * q);
        let a0_inv = 1.0 / (1.0 + alpha / a);
        self.b0 = (1.0 + alpha * a) * a0_inv;
        self.b1 = (-2.0 * cos_w) * a0_inv;
        self.b2 = (1.0 - alpha * a) * a0_inv;
        self.a1 = (-2.0 * cos_w) * a0_inv;
        self.a2 = (1.0 - alpha / a) * a0_inv;
    }

    fn set_high_shelf(&mut self, freq_hz: f32, q: f32, gain_db: f32, fs: f32) {
        let fc = freq_hz.clamp(100.0, fs * 0.45);
        let q = q.clamp(0.3, 2.5);
        let a = crate::dsp::exp10_db_pub(gain_db * 0.5);
        let sqrt_a = sqrt_pos(a);
        let w0 = 2.0 * core::f32::consts::PI * fc / fs;
        let (sin_w, cos_w) = libm_sin_cos(w0);
        let alpha = sin_w / (2.0 * q);
        let two_sa = 2.0 * sqrt_a * alpha;
        let ap1 = a + 1.0;
        let am1 = a - 1.0;
        let a0_inv = 1.0 / (ap1 - am1 * cos_w + two_sa);
        self.b0 = (a * (ap1 + am1 * cos_w + two_sa)) * a0_inv;
        self.b1 = (-2.0 * a * (am1 + ap1 * cos_w)) * a0_inv;
        self.b2 = (a * (ap1 + am1 * cos_w - two_sa)) * a0_inv;
        self.a1 = (2.0 * (am1 - ap1 * cos_w)) * a0_inv;
        self.a2 = (ap1 - am1 * cos_w - two_sa) * a0_inv;
    }

    #[inline(always)]
    fn process(&mut self, x: f32) -> f32 {
        let y = self.b0 * x + self.z1;
        let z1 = self.b1 * x - self.a1 * y + self.z2;
        let z2 = self.b2 * x - self.a2 * y;
        self.z1 = if z1.is_finite() { z1 } else { 0.0 };
        self.z2 = if z2.is_finite() { z2 } else { 0.0 };
        y
    }
}

#[inline]
fn sqrt_pos(x: f32) -> f32 {
    if x <= 0.0 {
        return 0.0;
    }
    let mut y = f32::from_bits(0x1FBD_1DF5 + (x.to_bits() >> 1));
    y = 0.5 * (y + x / y);
    y = 0.5 * (y + x / y);
    0.5 * (y + x / y)
}

#[inline]
fn libm_sin_cos(rad: f32) -> (f32, f32) {
    let inv_2pi = core::f32::consts::FRAC_1_PI * 0.5;
    let p = rad * inv_2pi;
    let p = p - (p as i32) as f32;
    let p = if p < 0.0 { p + 1.0 } else { p };
    let s = crate::dsp::fast_sin_pub(p);
    let c = crate::dsp::fast_sin_pub(if p + 0.25 >= 1.0 { p - 0.75 } else { p + 0.25 });
    (s, c)
}

#[derive(Debug, Clone, Copy)]
struct AcousticChannel {
    b: [BodyBiquad; 5],
    shimmer_lp: f32,
}

impl AcousticChannel {
    const fn zeroed() -> Self {
        Self {
            b: [BodyBiquad::identity(); 5],
            shimmer_lp: 0.0,
        }
    }

    fn clear(&mut self) {
        for f in &mut self.b {
            f.clear();
        }
        self.shimmer_lp = 0.0;
    }
}

/// Isolated stereo Acoustic Body / Piezo Simulator (`~260 B`, zero heap/DTCM bloat).
#[derive(Debug, Clone, Copy)]
pub struct AcousticSimState {
    ch: [AcousticChannel; 2],
    cached_key: u64,
    gain: f32,
    shimmer: f32,
}

impl Default for AcousticSimState {
    fn default() -> Self {
        Self::new()
    }
}

impl AcousticSimState {
    pub const fn new() -> Self {
        Self {
            ch: [AcousticChannel::zeroed(), AcousticChannel::zeroed()],
            cached_key: u64::MAX,
            gain: 1.0,
            shimmer: 0.12,
        }
    }

    pub fn reset(&mut self) {
        self.ch[0].clear();
        self.ch[1].clear();
        self.cached_key = u64::MAX;
    }

    /// Configures coefficients only when parameters change (`u64` dirty key).
    /// Params: `p[0]=Body (0=Jumbo,1=Dread,2=Parlor,3=Piezo Clean)`, `p[1]=Size/Top`,
    /// `p[2]=Body Res`, `p[3]=Treble/Air`, `p[4]=Input (0=Mag,1=Piezo)`, `p[5]=Level (50=unity)`.
    pub fn configure(&mut self, p: &[f32], fs: f32) {
        let fs = if fs.is_finite() { fs.clamp(8_000.0, 192_000.0) } else { 48_000.0 };
        let p_at = |i: usize, def: f32| {
            p.get(i)
                .copied()
                .filter(|v| v.is_finite())
                .unwrap_or(def)
        };
        let body = (p_at(0, 0.0).clamp(0.0, 3.0) + 0.5) as u8;
        let size = p_at(1, 55.0).clamp(0.0, 100.0);
        let res = p_at(2, 50.0).clamp(0.0, 100.0);
        let air = p_at(3, 55.0).clamp(0.0, 100.0);
        let piezo_in = p_at(4, 0.0) >= 0.5;
        let lvl = p_at(5, 50.0).clamp(0.0, 100.0);

        let fs_q = if fs < 46_000.0 { 0u64 } else { 1u64 };
        let key = ((body as u64) << 40)
            | ((size as u64) << 32)
            | ((res as u64) << 24)
            | ((air as u64) << 16)
            | ((u64::from(piezo_in)) << 8)
            | (lvl as u64)
            | (fs_q << 48);
        self.gain = crate::dsp::exp10_db_pub((lvl - 50.0) * 0.24);
        if self.cached_key == key {
            return;
        }
        self.cached_key = key;

        // Body acoustic formants (air mode, top/back mode, woody mid, anti-quack notch, spruce shelf)
        let (f_air, f_top, f_mid, f_notch, g_air, g_top, g_notch) = match body {
            0 => (94.0, 210.0, 440.0, 960.0, 6.5, 4.5, -5.5),   // Jumbo
            1 => (104.0, 232.0, 485.0, 1050.0, 5.5, 4.0, -5.0), // Dread
            2 => (124.0, 285.0, 560.0, 1180.0, 4.2, 4.2, -4.2), // Parlor
            _ => (112.0, 240.0, 520.0, 1320.0, 1.5, 1.2, -3.5), // Piezo Clean
        };
        let sz_scale = 1.22 - (size * 0.01) * 0.44; // bigger size shifts modes lower
        let res_scale = 0.35 + (res * 0.01) * 1.15;
        let air_db = (air - 40.0) * 0.14 + if piezo_in { -1.5 } else { 3.8 };
        let quack_db = if piezo_in { g_notch - 3.5 } else { g_notch };
        let mid_db = if piezo_in { -3.8 } else { -2.8 * (res * 0.01) };
        self.shimmer = if piezo_in { 0.04 } else { 0.06 + (air * 0.01) * 0.10 };

        for c in &mut self.ch {
            c.b[0].set_peaking(f_air * sz_scale, 2.2, g_air * res_scale, fs);
            c.b[1].set_peaking(f_top * sz_scale, 1.9, g_top * res_scale, fs);
            c.b[2].set_peaking(f_mid * sz_scale, 1.4, mid_db, fs);
            c.b[3].set_peaking(f_notch, 2.8, quack_db, fs);
            c.b[4].set_high_shelf(3800.0, 0.72, air_db, fs);
        }
    }

    /// Processes a stereo block in-place respecting `route` (`0=Stereo, 1=L only, 2=R only`).
    pub fn process_block(
        &mut self,
        left: &mut [f32],
        right: &mut [f32],
        p: &[f32],
        route: u8,
        fs: f32,
    ) {
        self.configure(p, fs);
        let n = left.len().min(right.len());
        let g = self.gain;
        let shim = self.shimmer;
        if route != 2 {
            let c = &mut self.ch[0];
            for s in &mut left[..n] {
                let x = if s.is_finite() { *s } else { 0.0 };
                let mut y = x;
                for f in &mut c.b {
                    y = f.process(y);
                }
                c.shimmer_lp += 0.25 * (y - c.shimmer_lp);
                let hi = y - c.shimmer_lp;
                *s = (y + hi * shim) * g;
            }
        }
        if route != 1 {
            let c = &mut self.ch[1];
            for s in &mut right[..n] {
                let x = if s.is_finite() { *s } else { 0.0 };
                let mut y = x;
                for f in &mut c.b {
                    y = f.process(y);
                }
                c.shimmer_lp += 0.25 * (y - c.shimmer_lp);
                let hi = y - c.shimmer_lp;
                *s = (y + hi * shim) * g;
            }
        }
    }
}
