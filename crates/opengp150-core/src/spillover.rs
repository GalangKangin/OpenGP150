// SPDX-License-Identifier: GPL-3.0-only
// OpenGP150-Core — Preset-to-Preset Spillover (Trails) engine.
// Captures the active preset's outgoing wet DLY/RVB tail into isolated `.sdram_bss` rings
// and drains it smoothly across preset switches with a 5 ms click-free crossfade,
// auto-disabling when tail energy decays below -90 dBFS (0 CPU overhead when idle).

pub const SPILL_RING_LEN: usize = 16_384; // 341 ms capture ring @ 48 kHz
const SPILL_RING_MASK: usize = SPILL_RING_LEN - 1;
const SPILL_XFADE_SAMPLES: u16 = 240; // 5.0 ms @ 48 kHz
const SPILL_SILENCE_THRESH: f32 = 3.162_277_6e-5; // -90 dBFS

/// External `.sdram_bss` ring buffers (~128 KiB total, zero DTCM/OCRAM impact).
#[repr(C, align(32))]
pub struct SpilloverBuf {
    pub cap_l: [f32; SPILL_RING_LEN],
    pub cap_r: [f32; SPILL_RING_LEN],
}

impl SpilloverBuf {
    pub const fn zeroed() -> Self {
        Self {
            cap_l: [0.0; SPILL_RING_LEN],
            cap_r: [0.0; SPILL_RING_LEN],
        }
    }

    pub fn clear(&mut self) {
        self.cap_l.fill(0.0);
        self.cap_r.fill(0.0);
    }
}

/// Compact runtime state for Preset Spillover (~32 B).
#[derive(Debug, Clone, Copy)]
pub struct SpilloverEngine {
    cap_wp: usize,
    cap_len: usize,
    drain_rp: usize,
    draining: bool,
    drain_fb: f32,
    drain_lp_l: f32,
    drain_lp_r: f32,
    fade_pos: u16,
    silent_blocks: u16,
}

impl Default for SpilloverEngine {
    fn default() -> Self {
        Self::new()
    }
}

impl SpilloverEngine {
    pub const fn new() -> Self {
        Self {
            cap_wp: 0,
            cap_len: 0,
            drain_rp: 0,
            draining: false,
            drain_fb: 0.45,
            drain_lp_l: 0.0,
            drain_lp_r: 0.0,
            fade_pos: 0,
            silent_blocks: 0,
        }
    }

    #[inline]
    pub fn is_draining(&self) -> bool {
        self.draining
    }

    pub fn reset(&mut self, buf: Option<&mut SpilloverBuf>) {
        self.cap_wp = 0;
        self.cap_len = 0;
        self.drain_rp = 0;
        self.draining = false;
        self.drain_fb = 0.45;
        self.drain_lp_l = 0.0;
        self.drain_lp_r = 0.0;
        self.fade_pos = 0;
        self.silent_blocks = 0;
        if let Some(b) = buf {
            b.clear();
        }
    }

    /// Continuously records the outgoing wet bus (`DLY`/`RVB` delta or post-wet mix) while spillover is enabled.
    pub fn capture_wet(&mut self, buf: &mut SpilloverBuf, l: &[f32], r: &[f32]) {
        if self.draining {
            return;
        }
        let n = l.len().min(r.len());
        let mut wp = self.cap_wp;
        for i in 0..n {
            buf.cap_l[wp] = if l[i].is_finite() { l[i] } else { 0.0 };
            buf.cap_r[wp] = if r[i].is_finite() { r[i] } else { 0.0 };
            wp = (wp + 1) & SPILL_RING_MASK;
        }
        self.cap_wp = wp;
        self.cap_len = (self.cap_len + n).min(SPILL_RING_LEN);
    }

    /// Hands the captured tail ring to the isolated decaying drain loop (`5 ms` click-free ramp-in).
    pub fn trigger(&mut self, decay_fb: f32) {
        self.drain_rp = if self.cap_len >= SPILL_RING_LEN {
            self.cap_wp
        } else {
            0
        };
        self.draining = true;
        self.drain_fb = decay_fb.clamp(0.15, 0.82);
        self.drain_lp_l = 0.0;
        self.drain_lp_r = 0.0;
        self.fade_pos = 0;
        self.silent_blocks = 0;
    }

    /// Adds the decaying spillover tail into `(out_l, out_r)` and auto-stops once `< -90 dBFS`.
    pub fn process_add(&mut self, buf: &mut SpilloverBuf, out_l: &mut [f32], out_r: &mut [f32]) {
        if !self.draining {
            return;
        }
        let n = out_l.len().min(out_r.len());
        let mut rp = self.drain_rp;
        let fb = self.drain_fb;
        let mut lp_l = self.drain_lp_l;
        let mut lp_r = self.drain_lp_r;
        let mut fade = self.fade_pos;
        let mut blk_pk = 0.0f32;
        const INV_XF: f32 = 1.0 / (SPILL_XFADE_SAMPLES as f32);

        for i in 0..n {
            let sl = buf.cap_l[rp];
            let sr = buf.cap_r[rp];
            // Soft one-pole darkening matches natural analog delay/reverb tail decay
            lp_l += 0.35 * (sl - lp_l);
            lp_r += 0.35 * (sr - lp_r);
            let next_l = lp_l * fb;
            let next_r = lp_r * fb;
            buf.cap_l[rp] = if next_l.abs() < 1e-12 { 0.0 } else { next_l };
            buf.cap_r[rp] = if next_r.abs() < 1e-12 { 0.0 } else { next_r };

            let env = if fade < SPILL_XFADE_SAMPLES {
                let g = (fade as f32) * INV_XF;
                fade += 1;
                g
            } else {
                1.0
            };
            let add_l = lp_l * env * 0.72;
            let add_r = lp_r * env * 0.72;
            blk_pk = blk_pk.max(add_l.abs().max(add_r.abs()));
            out_l[i] += add_l;
            out_r[i] += add_r;
            rp = (rp + 1) & SPILL_RING_MASK;
        }
        self.drain_rp = rp;
        self.drain_lp_l = lp_l;
        self.drain_lp_r = lp_r;
        self.fade_pos = fade;
        if blk_pk < SPILL_SILENCE_THRESH {
            self.silent_blocks = self.silent_blocks.saturating_add(1);
            if self.silent_blocks >= 256 {
                self.draining = false;
                buf.clear();
            }
        } else {
            self.silent_blocks = 0;
        }
    }
}
