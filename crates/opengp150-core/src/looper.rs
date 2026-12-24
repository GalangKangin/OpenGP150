// SPDX-License-Identifier: GPL-3.0-only
// OpenGP150-Core — 3-Minute (180 s) Hardware Looper engine backed by external SEMC SDRAM.

/// Maximum hardware loop length at 48 kHz (`180 s * 48,000 Hz = 8,640,000` samples).
pub const LOOPER_MAX_SAMPLES: usize = 180 * 48_000;

/// Click-free seam crossfade length at loop wrap boundaries (`5.0 ms` @ 48 kHz).
pub const LOOPER_XFADE_SAMPLES: usize = 240;

const INV_I16_SCALE: f32 = 1.0 / 32767.0;
const I16_FULL_SCALE: f32 = 32767.0;

/// Transport state of the hardware looper (`#[repr(u8)]` wire-safe).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum LooperState {
    Empty = 0,
    Recording = 1,
    Playing = 2,
    Overdubbing = 3,
    Stopped = 4,
}

impl LooperState {
    #[inline]
    pub const fn from_u8(v: u8) -> Self {
        match v {
            1 => Self::Recording,
            2 => Self::Playing,
            3 => Self::Overdubbing,
            4 => Self::Stopped,
            _ => Self::Empty,
        }
    }

    #[inline]
    pub const fn short_tag(self) -> &'static [u8; 4] {
        match self {
            Self::Empty => b"EMPT",
            Self::Recording => b"REC ",
            Self::Playing => b"PLAY",
            Self::Overdubbing => b"ODUB",
            Self::Stopped => b"STOP",
        }
    }
}

/// Wire snapshot exchanged over `CMD_CUSTOM_LOOPER` (`0x330E4`, 16 bytes).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LooperStatus {
    pub state: LooperState,
    pub post_fx: bool,
    pub level_pct: u8,
    pub feedback_pct: u8,
    pub undo_avail: bool,
    pub stereo_hw: bool,
    pub clip: bool,
    pub pos_ms: u32,
    pub len_ms: u32,
    pub max_ms: u32,
}

impl Default for LooperStatus {
    fn default() -> Self {
        Self {
            state: LooperState::Empty,
            post_fx: true,
            level_pct: 85,
            feedback_pct: 100,
            undo_avail: false,
            stereo_hw: false,
            clip: false,
            pos_ms: 0,
            len_ms: 0,
            max_ms: 180_000,
        }
    }
}

impl LooperStatus {
    pub const WIRE_LEN: usize = 20;

    pub fn encode(&self, out: &mut [u8; Self::WIRE_LEN]) {
        out.fill(0);
        out[0] = self.state as u8;
        out[1] = u8::from(self.post_fx);
        out[2] = self.level_pct.min(100);
        out[3] = self.feedback_pct.min(100);
        out[4] = u8::from(self.undo_avail);
        out[5] = u8::from(self.stereo_hw);
        out[6] = u8::from(self.clip);
        out[8..12].copy_from_slice(&self.pos_ms.to_le_bytes());
        out[12..16].copy_from_slice(&self.len_ms.to_le_bytes());
        out[16..20].copy_from_slice(&self.max_ms.to_le_bytes());
    }

    pub fn decode(bytes: &[u8]) -> Option<Self> {
        if bytes.len() < Self::WIRE_LEN {
            return None;
        }
        Some(Self {
            state: LooperState::from_u8(bytes[0]),
            post_fx: bytes[1] != 0,
            level_pct: bytes[2].min(100),
            feedback_pct: bytes[3].min(100),
            undo_avail: bytes[4] != 0,
            stereo_hw: bytes[5] != 0,
            clip: bytes[6] != 0,
            pos_ms: u32::from_le_bytes([bytes[8], bytes[9], bytes[10], bytes[11]]),
            len_ms: u32::from_le_bytes([bytes[12], bytes[13], bytes[14], bytes[15]]),
            max_ms: u32::from_le_bytes([bytes[16], bytes[17], bytes[18], bytes[19]]),
        })
    }
}

#[inline(always)]
fn next_tpdf_lsb(rng: &mut u32) -> f32 {
    // 2 independent 8-bit uniform draws summed to triangular [-1.0, +1.0] LSB dither.
    let mut x = *rng;
    x ^= x << 13;
    x ^= x >> 17;
    x ^= x << 5;
    *rng = x.max(1);
    let u1 = ((x & 0xFF) as f32) * (1.0 / 255.0);
    let u2 = (((x >> 8) & 0xFF) as f32) * (1.0 / 255.0);
    u1 - u2
}

#[inline(always)]
fn f32_to_i16_soft_tpdf(x: f32, rng: &mut u32) -> (i16, bool) {
    let s = if x.is_finite() { x } else { 0.0 };
    let clip = s.abs() >= 0.995;
    // Soft knee above +-0.85 so hot guitar/overdub peaks saturate cleanly without harsh digital wrap.
    let a = s.abs();
    let soft = if a <= 0.85 {
        s
    } else {
        let ex = a - 0.85;
        let comp = 0.85 + (ex / (1.0 + ex * 4.5));
        comp.min(0.999) * s.signum()
    };
    let q = (soft * I16_FULL_SCALE + next_tpdf_lsb(rng))
        .clamp(-I16_FULL_SCALE, I16_FULL_SCALE);
    (q as i16, clip)
}

fn splice_loop_seam(buf: &mut [i16], loop_len: usize) {
    if loop_len < 16 || loop_len > buf.len() {
        return;
    }
    let xfade = LOOPER_XFADE_SAMPLES.min(loop_len / 4).max(4);
    let inv = 1.0 / (xfade as f32);
    // Smooth linear crossfade across the loop end->start boundary so loop wraps never click.
    for i in 0..xfade {
        let g_tail = (1.0 - (i as f32 + 0.5) * inv).clamp(0.0, 1.0);
        let tail_idx = loop_len - xfade + i;
        let v_tail = buf[tail_idx] as f32;
        buf[tail_idx] = (v_tail * g_tail) as i16;
        let g_head = ((i as f32 + 0.5) * inv).clamp(0.0, 1.0);
        let v_head = buf[i] as f32;
        buf[i] = (v_head * g_head) as i16;
    }
}

/// Allocation-free `no_std` Looper state machine operating over caller-provided SDRAM/slice backing storage.
#[derive(Debug, Clone, Copy)]
pub struct HardwareLooper {
    pub state: LooperState,
    pub loop_len: usize,
    pub pos: usize,
    pub level_pct: u8,
    pub feedback_pct: u8,
    pub post_fx: bool,
    pub undo_valid: bool,
    pub undo_len: usize,
    pub stereo_hw: bool,
    pub clip_flag: bool,
    pub pending_rec_sync: bool,
    pub pending_play_sync: bool,
    rng: u32,
}

impl Default for HardwareLooper {
    fn default() -> Self {
        Self::new()
    }
}

impl HardwareLooper {
    pub const fn new() -> Self {
        Self {
            state: LooperState::Empty,
            loop_len: 0,
            pos: 0,
            level_pct: 85,
            feedback_pct: 100,
            post_fx: true,
            undo_valid: false,
            undo_len: 0,
            stereo_hw: false,
            clip_flag: false,
            pending_rec_sync: false,
            pending_play_sync: false,
            rng: 0x6D2B_79F5,
        }
    }

    pub fn init_defaults(&mut self) {
        *self = Self::new();
    }

    /// Snapshots `buf_l/buf_r` before overdubbing if an undo backing slice can fit `loop_len`.
    fn snapshot_for_undo(
        &mut self,
        buf_l: &[i16],
        buf_r: Option<&[i16]>,
        undo_l: Option<&mut [i16]>,
        undo_r: Option<&mut [i16]>,
    ) {
        self.undo_valid = false;
        self.undo_len = 0;
        let Some(ul) = undo_l else {
            return;
        };
        if self.loop_len == 0 || self.loop_len > ul.len() || self.loop_len > buf_l.len() {
            return;
        }
        ul[..self.loop_len].copy_from_slice(&buf_l[..self.loop_len]);
        if let (Some(br), Some(ur)) = (buf_r, undo_r)
            && br.len() >= self.loop_len
            && ur.len() >= self.loop_len
        {
            ur[..self.loop_len].copy_from_slice(&br[..self.loop_len]);
        }
        self.undo_valid = true;
        self.undo_len = self.loop_len;
    }

    fn commit_recording(&mut self, buf_l: &mut [i16], buf_r: Option<&mut [i16]>, target_state: LooperState) {
        let cap = buf_l.len().min(LOOPER_MAX_SAMPLES);
        let len = self.pos.clamp(64, cap);
        self.loop_len = len;
        self.pos = 0;
        splice_loop_seam(buf_l, len);
        if let Some(br) = buf_r {
            splice_loop_seam(br, len);
        }
        self.state = target_state;
    }

    /// Bar-quantized Rec/Play/Overdub trigger synced to the Drum Machine bar downbeat.
    /// When `bar_sync && drum_running`, queues `Empty/Stopped -> Recording` or `Recording -> Playing`
    /// until the next `on_drum_bar_downbeat()` call so loop lengths are exact integer bars.
    pub fn trigger_rec_play_synced(
        &mut self,
        bar_sync: bool,
        drum_running: bool,
        buf_l: &mut [i16],
        buf_r: Option<&mut [i16]>,
        undo_l: Option<&mut [i16]>,
        undo_r: Option<&mut [i16]>,
    ) {
        if bar_sync && drum_running {
            match self.state {
                LooperState::Empty | LooperState::Stopped => {
                    self.pending_rec_sync = true;
                    self.pending_play_sync = false;
                    return;
                }
                LooperState::Recording => {
                    self.pending_play_sync = true;
                    return;
                }
                _ => {}
            }
        }
        self.pending_rec_sync = false;
        self.pending_play_sync = false;
        self.trigger_rec_play_odub(buf_l, buf_r, undo_l, undo_r);
    }

    /// Fires queued bar-quantized looper transitions at exact drum bar downbeats (`step % steps_per_bar == 0`).
    pub fn on_drum_bar_downbeat(
        &mut self,
        buf_l: &mut [i16],
        buf_r: Option<&mut [i16]>,
        undo_l: Option<&mut [i16]>,
        undo_r: Option<&mut [i16]>,
    ) {
        if self.pending_rec_sync {
            self.pending_rec_sync = false;
            self.pending_play_sync = false;
            self.pos = 0;
            self.loop_len = 0;
            self.state = LooperState::Recording;
        } else if self.pending_play_sync {
            self.pending_play_sync = false;
            if self.state == LooperState::Recording {
                self.commit_recording(buf_l, buf_r, LooperState::Playing);
                let _ = (undo_l, undo_r);
            }
        }
    }

    /// Standard single-footswitch action: `Empty->Rec`, `Rec->Play`, `Play->Overdub`, `Odub->Play`, `Stopped->Play`.
    pub fn trigger_rec_play_odub(
        &mut self,
        buf_l: &mut [i16],
        buf_r: Option<&mut [i16]>,
        undo_l: Option<&mut [i16]>,
        undo_r: Option<&mut [i16]>,
    ) {
        match self.state {
            LooperState::Empty => {
                self.pos = 0;
                self.loop_len = 0;
                self.undo_valid = false;
                self.undo_len = 0;
                self.clip_flag = false;
                self.state = LooperState::Recording;
            }
            LooperState::Recording => {
                if self.pos < 64 {
                    self.clear();
                } else {
                    self.commit_recording(buf_l, buf_r, LooperState::Playing);
                }
            }
            LooperState::Playing => {
                if self.loop_len > 0 {
                    let br_ref = buf_r.as_deref();
                    self.snapshot_for_undo(buf_l, br_ref, undo_l, undo_r);
                    self.state = LooperState::Overdubbing;
                }
            }
            LooperState::Overdubbing => {
                self.state = LooperState::Playing;
            }
            LooperState::Stopped => {
                if self.loop_len > 0 {
                    self.pos = 0;
                    self.state = LooperState::Playing;
                } else {
                    self.pos = 0;
                    self.state = LooperState::Recording;
                }
            }
        }
    }

    pub fn stop(&mut self, buf_l: &mut [i16], buf_r: Option<&mut [i16]>) {
        match self.state {
            LooperState::Recording => {
                if self.pos < 64 {
                    self.clear();
                } else {
                    self.commit_recording(buf_l, buf_r, LooperState::Stopped);
                }
            }
            LooperState::Playing | LooperState::Overdubbing => {
                self.pos = 0;
                self.state = LooperState::Stopped;
            }
            LooperState::Empty | LooperState::Stopped => {}
        }
    }

    pub fn undo(
        &mut self,
        buf_l: &mut [i16],
        buf_r: Option<&mut [i16]>,
        undo_l: Option<&[i16]>,
        undo_r: Option<&[i16]>,
    ) -> bool {
        if self.state == LooperState::Recording {
            self.clear();
            return true;
        }
        if self.undo_valid && self.undo_len > 0 {
            if let Some(ul) = undo_l
                && ul.len() >= self.undo_len
                && buf_l.len() >= self.undo_len
            {
                buf_l[..self.undo_len].copy_from_slice(&ul[..self.undo_len]);
                if let (Some(br), Some(ur)) = (buf_r, undo_r)
                    && br.len() >= self.undo_len
                    && ur.len() >= self.undo_len
                {
                    br[..self.undo_len].copy_from_slice(&ur[..self.undo_len]);
                }
                self.loop_len = self.undo_len;
                self.pos = self.pos.min(self.loop_len - 1);
                self.undo_valid = false;
                if self.state == LooperState::Overdubbing {
                    self.state = LooperState::Playing;
                }
                return true;
            }
        }
        false
    }

    pub fn clear(&mut self) {
        self.state = LooperState::Empty;
        self.loop_len = 0;
        self.pos = 0;
        self.undo_valid = false;
        self.undo_len = 0;
        self.clip_flag = false;
    }

    pub fn status(&self, sample_rate: u32, max_samples: usize) -> LooperStatus {
        let sr = sample_rate.max(44_100) as u64;
        let to_ms = |s: usize| -> u32 { ((s as u64 * 1000) / sr) as u32 };
        LooperStatus {
            state: self.state,
            post_fx: self.post_fx,
            level_pct: self.level_pct.min(100),
            feedback_pct: self.feedback_pct.min(100),
            undo_avail: self.undo_valid,
            stereo_hw: self.stereo_hw,
            clip: self.clip_flag,
            pos_ms: to_ms(self.pos),
            len_ms: to_ms(self.loop_len),
            max_ms: to_ms(max_samples.min(LOOPER_MAX_SAMPLES)),
        }
    }

    /// Processes a stereo audio block (`<= 64` samples) in-place through the hardware looper.
    pub fn process_block(
        &mut self,
        left: &mut [f32],
        right: &mut [f32],
        buf_l: &mut [i16],
        mut buf_r: Option<&mut [i16]>,
    ) {
        let n = left.len().min(right.len());
        if n == 0 || buf_l.is_empty() {
            return;
        }
        let max_cap = buf_l.len().min(LOOPER_MAX_SAMPLES);
        let level_gain = (self.level_pct.min(100) as f32) * 0.01;
        let fb_gain = (self.feedback_pct.min(100) as f32) * 0.01;

        match self.state {
            LooperState::Empty | LooperState::Stopped => {}
            LooperState::Recording => {
                for i in 0..n {
                    if self.pos >= max_cap {
                        self.commit_recording(buf_l, buf_r.as_deref_mut(), LooperState::Playing);
                        // Finish remainder of block playing cleanly
                        for j in i..n {
                            let idx = self.pos;
                            let pl = (buf_l[idx] as f32) * INV_I16_SCALE * level_gain;
                            let pr = buf_r
                                .as_deref()
                                .map_or(pl, |r| (r[idx] as f32) * INV_I16_SCALE * level_gain);
                            left[j] += pl;
                            right[j] += pr;
                            self.pos = if idx + 1 >= self.loop_len { 0 } else { idx + 1 };
                        }
                        return;
                    }
                    let idx = self.pos;
                    if let Some(br) = buf_r.as_deref_mut() {
                        let (ql, cl) = f32_to_i16_soft_tpdf(left[i], &mut self.rng);
                        let (qr, cr) = f32_to_i16_soft_tpdf(right[i], &mut self.rng);
                        buf_l[idx] = ql;
                        br[idx] = qr;
                        self.clip_flag |= cl || cr;
                    } else {
                        let mono = 0.5 * (left[i] + right[i]);
                        let (qm, cm) = f32_to_i16_soft_tpdf(mono, &mut self.rng);
                        buf_l[idx] = qm;
                        self.clip_flag |= cm;
                    }
                    self.pos = idx + 1;
                }
            }
            LooperState::Playing => {
                if self.loop_len == 0 || self.loop_len > buf_l.len() {
                    self.clear();
                    return;
                }
                for i in 0..n {
                    let idx = self.pos % self.loop_len;
                    let pl = (buf_l[idx] as f32) * INV_I16_SCALE * level_gain;
                    let pr = buf_r
                        .as_deref()
                        .map_or(pl, |r| (r[idx] as f32) * INV_I16_SCALE * level_gain);
                    left[i] += pl;
                    right[i] += pr;
                    self.pos = if idx + 1 >= self.loop_len { 0 } else { idx + 1 };
                }
            }
            LooperState::Overdubbing => {
                if self.loop_len == 0 || self.loop_len > buf_l.len() {
                    self.clear();
                    return;
                }
                for i in 0..n {
                    let idx = self.pos % self.loop_len;
                    let old_l = (buf_l[idx] as f32) * INV_I16_SCALE;
                    if let Some(br) = buf_r.as_deref_mut() {
                        let old_r = (br[idx] as f32) * INV_I16_SCALE;
                        let new_l = old_l * fb_gain + left[i];
                        let new_r = old_r * fb_gain + right[i];
                        left[i] += old_l * level_gain;
                        right[i] += old_r * level_gain;
                        let (ql, cl) = f32_to_i16_soft_tpdf(new_l, &mut self.rng);
                        let (qr, cr) = f32_to_i16_soft_tpdf(new_r, &mut self.rng);
                        buf_l[idx] = ql;
                        br[idx] = qr;
                        self.clip_flag |= cl || cr;
                    } else {
                        let mono_in = 0.5 * (left[i] + right[i]);
                        let new_m = old_l * fb_gain + mono_in;
                        left[i] += old_l * level_gain;
                        right[i] += old_l * level_gain;
                        let (qm, cm) = f32_to_i16_soft_tpdf(new_m, &mut self.rng);
                        buf_l[idx] = qm;
                        self.clip_flag |= cm;
                    }
                    self.pos = if idx + 1 >= self.loop_len { 0 } else { idx + 1 };
                }
            }
        }
    }
}
