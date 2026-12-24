// SPDX-License-Identifier: GPL-3.0-only
// OpenGP150-Core — CC0 Real-Sample Acoustic Drum Engine (Virtuosity Drums).
// NOTE: Runs from XIP flash (do NOT tag with `.text.itcm*`) to preserve zero-wait ITCM headroom.

use crate::drum_kit_data::{
    DRUM_KIT_ULAW, DRUM_SAMPLE_COUNT, DRUM_SAMPLE_RANGES, SAMPLE_CLAVE, SAMPLE_COWBELL,
    SAMPLE_CRASH, SAMPLE_HH_CLOSED, SAMPLE_HH_OPEN, SAMPLE_KICK, SAMPLE_RIDE, SAMPLE_RIMSHOT,
    SAMPLE_SNARE, SAMPLE_TOM_HI, SAMPLE_TOM_LO, ULAW_TO_F32,
};
use crate::DrumState;

pub const DRUM_MAX_VOICES: usize = 8;
pub const DRUM_STYLE_COUNT: u8 = 16;
pub const DRUM_SUBDIV_COUNT: u8 = 5;
pub const DRUM_SUBDIV_NAMES: [&str; 5] = ["1/4", "1/8", "1/2", "1/8T", "1/16"];
pub const DRUM_STYLE_NAMES: [&str; 16] = [
    "Rock", "Funk", "DnB", "Metal", "Pop", "Click", "Punk",
    "Ballad", "Indie", "Swing", "Bossa", "Waltz 3/4", "Blues 6/8", "Rock 6/8", "Odd 5/4", "Prog 7/8",
];

/// Returns the number of 16th/8th-note steps per bar for groove `style`.
#[inline]
pub const fn steps_per_bar(style: u8) -> u8 {
    match style % DRUM_STYLE_COUNT {
        11 | 12 | 13 => 12, // 3/4 & 6/8
        14 => 20,           // 5/4
        15 => 14,           // 7/8
        _ => 16,            // 4/4
    }
}

/// Returns the compact time-signature label for groove `style`.
#[inline]
pub const fn style_time_sig(style: u8) -> &'static str {
    match style % DRUM_STYLE_COUNT {
        11 => "3/4",
        12 | 13 => "6/8",
        14 => "5/4",
        15 => "7/8",
        _ => "4/4",
    }
}
const PHASE_ONE: u64 = 1u64 << 32;
const FADE_OUT_DEC: f32 = 1.0 / 384.0; // 8.0 ms smooth fade-out @ 48 kHz
const HH_CHOKE_DEC: f32 = 1.0 / 96.0; // 2.0 ms hi-hat foot-close choke @ 48 kHz

#[derive(Clone, Copy, Debug)]
pub struct DrumVoice {
    pub active: bool,
    pub sample_id: u8,
    pub pos: u32,
    pub end: u32,
    pub gain_l: f32,
    pub gain_r: f32,
    pub choke_gain: f32,
    pub choke_dec: f32,
}

impl DrumVoice {
    pub const fn empty() -> Self {
        Self {
            active: false,
            sample_id: 0,
            pos: 0,
            end: 0,
            gain_l: 0.0,
            gain_r: 0.0,
            choke_gain: 1.0,
            choke_dec: 0.0,
        }
    }
}

/// Phase-continuous 64-step (4-bar 16th-note) polyphonic acoustic drum sample engine.
#[derive(Clone, Copy, Debug)]
pub struct DrumEngine {
    sample_rate: u32,
    step_phase: u64,
    master_fade: f32,
    step_idx: u8,
    was_enabled: bool,
    tone_lp_l: f32,
    tone_lp_r: f32,
    voices: [DrumVoice; DRUM_MAX_VOICES],
}

impl Default for DrumEngine {
    fn default() -> Self {
        Self::new()
    }
}

impl DrumEngine {
    pub const fn new() -> Self {
        Self {
            sample_rate: crate::SAMPLE_RATE,
            step_phase: 0,
            master_fade: 0.0,
            step_idx: 0,
            was_enabled: false,
            tone_lp_l: 0.0,
            tone_lp_r: 0.0,
            voices: [DrumVoice::empty(); DRUM_MAX_VOICES],
        }
    }

    pub fn reset(&mut self, sample_rate: u32) {
        self.sample_rate = if sample_rate >= 44_100 {
            sample_rate
        } else {
            crate::SAMPLE_RATE
        };
        self.step_phase = 0;
        self.master_fade = 0.0;
        self.step_idx = 0;
        self.was_enabled = false;
        self.voices = [DrumVoice::empty(); DRUM_MAX_VOICES];
    }

    #[inline]
    pub fn step_idx(&self) -> u8 {
        self.step_idx
    }

    #[inline]
    pub fn is_idle(&self) -> bool {
        !self.was_enabled && self.master_fade <= 0.0 && !self.voices.iter().any(|v| v.active)
    }

    #[inline]
    pub fn active_voice_count(&self) -> usize {
        self.voices.iter().filter(|v| v.active).count()
    }

    #[inline]
    pub fn is_open_hh_choking(&self) -> bool {
        self.voices
            .iter()
            .any(|v| v.active && v.sample_id == SAMPLE_HH_OPEN && v.choke_dec > 0.0)
    }

    /// Returns a bitmask of currently active `sample_id`s (bit `id`).
    #[inline]
    pub fn active_sample_mask(&self) -> u16 {
        let mut mask = 0u16;
        for v in &self.voices {
            if v.active && (v.sample_id as usize) < DRUM_SAMPLE_COUNT {
                mask |= 1u16 << v.sample_id;
            }
        }
        mask
    }

    /// Returns the bitmask of drum kit samples triggered on `(style, subdiv, step)`.
    pub fn step_sample_mask(style: u8, subdiv: u8, step: u8) -> u16 {
        let mut eng = Self::new();
        eng.trigger_step(style, subdiv, step);
        eng.active_sample_mask()
    }

    #[inline]
    fn sample_pan(sample_id: u8) -> f32 {
        match sample_id {
            SAMPLE_HH_CLOSED | SAMPLE_HH_OPEN => -0.26,
            SAMPLE_RIDE => 0.30,
            SAMPLE_CRASH => 0.20,
            SAMPLE_TOM_HI => -0.22,
            SAMPLE_TOM_LO => 0.24,
            SAMPLE_RIMSHOT => -0.08,
            _ => 0.0,
        }
    }

    /// Triggers one acoustic hit into the 8-voice pool (stealing the most-progressed voice if full).
    pub fn trigger(&mut self, sample_id: u8, velocity: f32) {
        if (sample_id as usize) >= DRUM_SAMPLE_COUNT || velocity <= 0.001 {
            return;
        }
        if sample_id == SAMPLE_HH_CLOSED {
            for v in &mut self.voices {
                if v.active && v.sample_id == SAMPLE_HH_OPEN && v.choke_dec == 0.0 {
                    v.choke_dec = HH_CHOKE_DEC;
                }
            }
        }
        let (off, len) = DRUM_SAMPLE_RANGES[sample_id as usize];
        let end = off.saturating_add(len).min(DRUM_KIT_ULAW.len() as u32);
        if off >= end {
            return;
        }

        let pan = Self::sample_pan(sample_id);
        let vel = velocity.clamp(0.0, 1.25);
        // Constant-power-like stereo balance around center.
        let gain_l = vel * (1.0 - pan * 0.65);
        let gain_r = vel * (1.0 + pan * 0.65);

        let mut target_idx = None;
        let mut best_progress = -1.0f32;
        let mut fallback_idx = 0usize;
        for (i, v) in self.voices.iter().enumerate() {
            if !v.active {
                target_idx = Some(i);
                break;
            }
            let total = (v.end.saturating_sub(DRUM_SAMPLE_RANGES[v.sample_id as usize].0)).max(1) as f32;
            let done = v.pos.saturating_sub(DRUM_SAMPLE_RANGES[v.sample_id as usize].0) as f32;
            let prog = done / total;
            if prog > best_progress {
                best_progress = prog;
                fallback_idx = i;
            }
        }
        let slot = target_idx.unwrap_or(fallback_idx);
        self.voices[slot] = DrumVoice {
            active: true,
            sample_id,
            pos: off,
            end,
            gain_l,
            gain_r,
            choke_gain: 1.0,
            choke_dec: 0.0,
        };
    }

    fn trigger_step(&mut self, style: u8, subdiv: u8, step: u8) {
        let bar = (step >> 4) & 3;
        let s = step & 15;
        match style % DRUM_STYLE_COUNT {
            0 => {
                // Rock: punchy 4-bar groove with Crash on bar 1 and bar-4 Tom fill
                if bar == 0 && s == 0 {
                    self.trigger(SAMPLE_CRASH, 0.68);
                }
                if s == 0 || s == 7 || (bar != 3 && s == 10) {
                    self.trigger(SAMPLE_KICK, 0.96);
                }
                if s == 4 || s == 12 {
                    self.trigger(SAMPLE_SNARE, 0.94);
                }
                if bar == 3 && s >= 13 {
                    match s {
                        13 | 14 => self.trigger(SAMPLE_TOM_HI, if s == 13 { 0.88 } else { 0.78 }),
                        _ => self.trigger(SAMPLE_TOM_LO, 0.92),
                    }
                } else if (s & 1) == 0 {
                    if bar != 3 && s == 14 {
                        self.trigger(SAMPLE_HH_OPEN, 0.56);
                    } else if !(bar == 0 && s == 0) {
                        let vel = if (s & 3) == 0 { 0.72 } else { 0.46 };
                        self.trigger(SAMPLE_HH_CLOSED, vel);
                    }
                }
            }
            1 => {
                // Funk: tight 16th-note pocket with ghost snares, rimshot, and bar-3 cowbell
                if s == 0 || s == 2 || s == 7 || s == 10 {
                    self.trigger(SAMPLE_KICK, if s == 0 { 0.96 } else { 0.84 });
                }
                if s == 4 || s == 12 {
                    self.trigger(SAMPLE_SNARE, 0.92);
                    if (bar & 1) == 1 && s == 12 {
                        self.trigger(SAMPLE_RIMSHOT, 0.42);
                    }
                } else if s == 9 || s == 15 {
                    self.trigger(SAMPLE_SNARE, 0.30);
                }
                if (bar == 0 || bar == 2) && s == 14 {
                    self.trigger(SAMPLE_HH_OPEN, 0.58);
                } else {
                    let vel = if (s & 3) == 0 {
                        0.68
                    } else if (s & 1) == 0 {
                        0.50
                    } else {
                        0.32
                    };
                    self.trigger(SAMPLE_HH_CLOSED, vel);
                }
                if bar == 2 && (s == 0 || s == 6) {
                    self.trigger(SAMPLE_COWBELL, 0.36);
                }
            }
            2 => {
                // Drum & Bass: brisk 2-step breakbeat with ghost notes and bars 3-4 Ride
                if s == 0 || s == 10 {
                    self.trigger(SAMPLE_KICK, 0.98);
                }
                if s == 4 || s == 12 {
                    self.trigger(SAMPLE_SNARE, 0.95);
                } else if s == 7 || s == 9 || (bar == 3 && s == 15) {
                    self.trigger(SAMPLE_SNARE, 0.32);
                }
                if (bar == 0 || bar == 2) && s == 14 {
                    self.trigger(SAMPLE_HH_OPEN, 0.54);
                } else {
                    let vel = if (s & 3) == 0 {
                        0.62
                    } else if (s & 1) == 0 {
                        0.44
                    } else {
                        0.28
                    };
                    self.trigger(SAMPLE_HH_CLOSED, vel);
                }
                if bar >= 2 && (s & 1) == 0 {
                    self.trigger(SAMPLE_RIDE, 0.42);
                }
            }
            3 => {
                // Metal: tight double-kick, Ride/Crash accents, Rimshot punch, bar-4 tom fill
                if (bar == 0 || bar == 2) && s == 0 {
                    self.trigger(SAMPLE_CRASH, 0.70);
                }
                let kick_hit = if bar == 3 {
                    s == 0 || s == 2 || s == 4 || s == 6 || s == 8 || s == 10
                } else {
                    (s & 1) == 0 && s <= 10 || s == 14
                };
                if kick_hit {
                    self.trigger(SAMPLE_KICK, 0.98);
                }
                if s == 4 || s == 12 {
                    self.trigger(SAMPLE_SNARE, 0.94);
                    self.trigger(SAMPLE_RIMSHOT, 0.48);
                }
                if bar == 3 && s >= 13 {
                    match s {
                        13 | 14 => self.trigger(SAMPLE_TOM_HI, 0.88),
                        _ => self.trigger(SAMPLE_TOM_LO, 0.94),
                    }
                } else if (s & 1) == 0 {
                    self.trigger(SAMPLE_RIDE, if (s & 3) == 0 { 0.58 } else { 0.42 });
                }
            }
            4 => {
                // Pop: clean four-on-the-pocket acoustic pop groove
                if bar == 0 && s == 0 {
                    self.trigger(SAMPLE_CRASH, 0.52);
                }
                if s == 0 || s == 8 || ((bar & 1) == 1 && s == 10) {
                    self.trigger(SAMPLE_KICK, 0.90);
                }
                if s == 4 || s == 12 {
                    self.trigger(SAMPLE_SNARE, 0.86);
                    if (bar & 1) == 1 && s == 4 {
                        self.trigger(SAMPLE_RIMSHOT, 0.36);
                    }
                }
                if (bar == 1 || bar == 3) && s == 14 {
                    self.trigger(SAMPLE_HH_OPEN, 0.52);
                } else {
                    let vel = if (s & 3) == 0 {
                        0.60
                    } else if (s & 1) == 0 {
                        0.44
                    } else {
                        0.28
                    };
                    self.trigger(SAMPLE_HH_CLOSED, vel);
                }
            }
            5 => {
                // Metronome: crisp acoustic Cowbell downbeat + Clave beats across 1/2, 1/4, 1/8, 1/8T, 1/16
                if subdiv == 3 {
                    let t = step % 12;
                    if t == 0 {
                        self.trigger(SAMPLE_COWBELL, 0.88);
                    } else if t == 3 || t == 6 || t == 9 {
                        self.trigger(SAMPLE_CLAVE, 0.78);
                    } else {
                        self.trigger(SAMPLE_CLAVE, 0.42);
                    }
                } else {
                    let hit = match subdiv {
                        2 => {
                            if s == 0 {
                                Some((SAMPLE_COWBELL, 0.88))
                            } else if s == 8 {
                                Some((SAMPLE_CLAVE, 0.78))
                            } else {
                                None
                            }
                        }
                        1 => {
                            if s == 0 {
                                Some((SAMPLE_COWBELL, 0.88))
                            } else if (s & 3) == 0 {
                                Some((SAMPLE_CLAVE, 0.78))
                            } else if (s & 1) == 0 {
                                Some((SAMPLE_CLAVE, 0.46))
                            } else {
                                None
                            }
                        }
                        4 => {
                            if s == 0 {
                                Some((SAMPLE_COWBELL, 0.88))
                            } else if (s & 3) == 0 {
                                Some((SAMPLE_CLAVE, 0.78))
                            } else if (s & 1) == 0 {
                                Some((SAMPLE_CLAVE, 0.48))
                            } else {
                                Some((SAMPLE_CLAVE, 0.30))
                            }
                        }
                        _ => {
                            if s == 0 {
                                Some((SAMPLE_COWBELL, 0.88))
                            } else if (s & 3) == 0 {
                                Some((SAMPLE_CLAVE, 0.78))
                            } else {
                                None
                            }
                        }
                    };
                    if let Some((sample_id, vel)) = hit {
                        self.trigger(sample_id, vel);
                    }
                }
            }
            6 => {
                // Punk (style 6): fast skate-punk groove with straight 1/8th hats and Kick-Snare-Kick-Kick-Snare
                if (bar == 0 || bar == 2) && s == 0 {
                    self.trigger(SAMPLE_CRASH, 0.78);
                }
                if !(bar == 3 && s >= 13) && (s == 0 || s == 8 || s == 10) {
                    let vel = match s {
                        0 => 1.00,
                        8 => 0.98,
                        _ => 0.94,
                    };
                    self.trigger(SAMPLE_KICK, vel);
                }
                if s == 4 || s == 12 {
                    self.trigger(SAMPLE_SNARE, 0.98);
                    self.trigger(SAMPLE_RIMSHOT, 0.58);
                }
                if bar == 3 && s >= 13 {
                    match s {
                        13 => self.trigger(SAMPLE_SNARE, 0.86),
                        14 => {
                            self.trigger(SAMPLE_TOM_HI, 0.92);
                            self.trigger(SAMPLE_KICK, 0.90);
                        }
                        _ => {
                            self.trigger(SAMPLE_TOM_LO, 0.96);
                            self.trigger(SAMPLE_SNARE, 0.82);
                        }
                    }
                } else if (s & 1) == 0 {
                    if (bar == 1 || bar == 2) && s == 14 {
                        self.trigger(SAMPLE_HH_OPEN, 0.56);
                    } else if !((bar == 0 || bar == 2) && s == 0) {
                        let vel = if (s & 3) == 0 { 0.78 } else { 0.62 };
                        self.trigger(SAMPLE_HH_CLOSED, vel);
                    }
                }
            }
            7 => {
                // Pop Ballad 4/4
                if s == 0 || s == 10 { self.trigger(SAMPLE_KICK, 0.86); }
                if s == 4 || s == 12 { self.trigger(SAMPLE_RIMSHOT, 0.78); }
                if (s & 1) == 0 { self.trigger(SAMPLE_HH_CLOSED, if (s & 3) == 0 { 0.55 } else { 0.34 }); }
            }
            8 => {
                // Indie Rock 4/4
                if s == 0 || s == 6 || s == 8 { self.trigger(SAMPLE_KICK, 0.92); }
                if s == 4 || s == 12 { self.trigger(SAMPLE_SNARE, 0.88); }
                if (s & 1) == 0 { self.trigger(if s == 14 { SAMPLE_HH_OPEN } else { SAMPLE_HH_CLOSED }, 0.58); }
            }
            9 => {
                // Jazz Swing 4/4
                if s == 0 || s == 10 { self.trigger(SAMPLE_KICK, 0.74); }
                if s == 4 || s == 12 { self.trigger(SAMPLE_HH_CLOSED, 0.58); }
                if s == 0 || s == 4 || s == 7 || s == 8 || s == 12 || s == 15 { self.trigger(SAMPLE_RIDE, 0.64); }
                if bar == 3 && s == 14 { self.trigger(SAMPLE_RIMSHOT, 0.48); }
            }
            10 => {
                // Bossa Latin 4/4
                if s == 0 || s == 6 || s == 8 || s == 14 { self.trigger(SAMPLE_KICK, 0.76); }
                if s == 0 || s == 3 || s == 6 || s == 10 || s == 12 { self.trigger(SAMPLE_CLAVE, 0.68); }
                if (s & 1) == 0 { self.trigger(SAMPLE_HH_CLOSED, 0.40); }
            }
            11 => {
                // Waltz 3/4 (12 steps/bar)
                let m = step % 12;
                if m == 0 { self.trigger(SAMPLE_KICK, 0.90); }
                if m == 4 || m == 8 { self.trigger(SAMPLE_SNARE, 0.62); }
                if m == 0 || m == 4 || m == 8 { self.trigger(SAMPLE_RIDE, 0.56); }
            }
            12 => {
                // Slow Blues 6/8 (12 steps/bar)
                let m = step % 12;
                if m == 0 || m == 10 { self.trigger(SAMPLE_KICK, 0.88); }
                if m == 6 { self.trigger(SAMPLE_SNARE, 0.86); }
                if (m & 1) == 0 { self.trigger(SAMPLE_RIDE, if m == 0 || m == 6 { 0.62 } else { 0.42 }); }
            }
            13 => {
                // Rock 6/8 (12 steps/bar)
                let m = step % 12;
                if m == 0 || m == 2 || m == 8 { self.trigger(SAMPLE_KICK, 0.94); }
                if m == 6 { self.trigger(SAMPLE_SNARE, 0.94); }
                if (m & 1) == 0 { self.trigger(if m == 0 { SAMPLE_CRASH } else { SAMPLE_HH_CLOSED }, 0.60); }
            }
            14 => {
                // Odd 5/4 (20 steps/bar)
                let m = step % 20;
                if m == 0 || m == 8 || m == 12 { self.trigger(SAMPLE_KICK, 0.92); }
                if m == 4 || m == 16 { self.trigger(SAMPLE_SNARE, 0.90); }
                if (m & 1) == 0 { self.trigger(SAMPLE_RIDE, if m == 0 || m == 12 { 0.64 } else { 0.44 }); }
            }
            _ => {
                // Prog 7/8 (14 steps/bar: 2+2+3 feel)
                let m = step % 14;
                if m == 0 || m == 4 || m == 8 || m == 12 { self.trigger(SAMPLE_KICK, 0.94); }
                if m == 6 || m == 10 { self.trigger(SAMPLE_SNARE, 0.92); }
                if (m & 1) == 0 { self.trigger(if m == 0 { SAMPLE_CRASH } else { SAMPLE_HH_CLOSED }, 0.64); }
            }
        }
    }

    /// Renders stereo acoustic drum audio with tilt EQ (`tone_0_100`: 50=flat).
    /// Returns `true` when a bar downbeat (`step % steps_per_bar == 0`) occurred in this block.
    pub fn process_stereo_block_with_tone(
        &mut self,
        left: &mut [f32],
        right: &mut [f32],
        drum: &DrumState,
        tone_0_100: u8,
    ) -> bool {
        let n = left.len().min(right.len());
        if n == 0 {
            return false;
        }
        let enabled = drum.enabled && drum.volume > 0;
        let any_active = self.voices.iter().any(|v| v.active);
        if !enabled && (!any_active || self.master_fade <= 0.0) {
            self.was_enabled = false;
            self.master_fade = 0.0;
            for v in &mut self.voices {
                v.active = false;
            }
            return false;
        }

        let sr = if self.sample_rate >= 44_100 {
            self.sample_rate
        } else {
            crate::SAMPLE_RATE
        };
        let bpm = drum.bpm.clamp(40, 250) as u64;
        let style = drum.style % DRUM_STYLE_COUNT;
        let subdiv = drum.subdivision % DRUM_SUBDIV_COUNT;
        let bar_steps = steps_per_bar(style) as u16;
        let (phase_inc, step_mod): (u64, u16) = if style == 5 && subdiv == 3 {
            let denom = (sr as u64) * 20;
            (((bpm << 32) + (denom >> 1)) / denom, 48)
        } else if style == 5 {
            let denom = (sr as u64) * 15;
            (((bpm << 32) + (denom >> 1)) / denom, 64)
        } else if bar_steps != 16 {
            let denom = (sr as u64) * 30;
            let eff_bpm_x2 = match subdiv {
                0 => bpm * 2,
                1 => (bpm * 4).min(640),
                2 => bpm.max(40),
                3 => (bpm * 3).min(640),
                _ => (bpm * 8).min(640),
            };
            (((eff_bpm_x2 << 32) + (denom >> 1)) / denom, bar_steps)
        } else {
            let eff_bpm_x2 = match subdiv {
                0 => bpm * 2,
                1 => (bpm * 4).min(640),
                2 => bpm.max(40),
                3 => (bpm * 3).min(640),
                _ => (bpm * 8).min(640),
            };
            let denom = (sr as u64) * 30;
            (((eff_bpm_x2 << 32) + (denom >> 1)) / denom, 64)
        };
        let master_vol = (drum.volume.min(100) as f32) * 0.0085;
        let tilt = ((tone_0_100.min(100) as f32) - 50.0) * 0.02;
        let lo_g = (1.0 - tilt * 0.35).clamp(0.5, 1.4);
        let hi_g = (1.0 + tilt * 0.45).clamp(0.5, 1.5);
        let use_tone = tilt.abs() > 0.02;

        let mut hit_bar_downbeat = false;
        let just_started = enabled && !self.was_enabled;
        self.was_enabled = enabled;
        if just_started {
            self.step_idx = 0;
            self.step_phase = 0;
            self.master_fade = 1.0;
            self.trigger_step(style, subdiv, 0);
            hit_bar_downbeat = true;
        }

        for i in 0..n {
            if enabled {
                self.master_fade = 1.0;
                if !(just_started && i == 0) {
                    self.step_phase = self.step_phase.saturating_add(phase_inc);
                    if self.step_phase >= PHASE_ONE {
                        self.step_phase -= PHASE_ONE;
                        self.step_idx = ((self.step_idx as u16 + 1) % step_mod) as u8;
                        if (self.step_idx as u16) % bar_steps == 0 {
                            hit_bar_downbeat = true;
                        }
                        self.trigger_step(style, subdiv, self.step_idx);
                    }
                }
            } else {
                self.master_fade = (self.master_fade - FADE_OUT_DEC).max(0.0);
                if self.master_fade <= 0.0 {
                    for v in &mut self.voices {
                        v.active = false;
                    }
                    break;
                }
            }

            let gain_scale = master_vol * self.master_fade;
            let mut sum_l = 0.0f32;
            let mut sum_r = 0.0f32;
            for v in &mut self.voices {
                if !v.active {
                    continue;
                }
                let idx = v.pos as usize;
                if idx < (v.end as usize) && idx < DRUM_KIT_ULAW.len() {
                    let s = ULAW_TO_F32[DRUM_KIT_ULAW[idx] as usize] * v.choke_gain;
                    sum_l += s * v.gain_l;
                    sum_r += s * v.gain_r;
                    v.pos += 1;
                    if v.choke_dec > 0.0 {
                        v.choke_gain = (v.choke_gain - v.choke_dec).max(0.0);
                        if v.choke_gain <= 0.0 {
                            v.active = false;
                        }
                    }
                    if v.pos >= v.end {
                        v.active = false;
                    }
                } else {
                    v.active = false;
                }
            }
            if gain_scale > 0.0 {
                if use_tone {
                    self.tone_lp_l += 0.08 * (sum_l - self.tone_lp_l);
                    self.tone_lp_r += 0.08 * (sum_r - self.tone_lp_r);
                    sum_l = self.tone_lp_l * lo_g + (sum_l - self.tone_lp_l) * hi_g;
                    sum_r = self.tone_lp_r * lo_g + (sum_r - self.tone_lp_r) * hi_g;
                }
                left[i] += sum_l * gain_scale;
                right[i] += sum_r * gain_scale;
            }
        }
        hit_bar_downbeat
    }

    /// Renders stereo acoustic drum audio and adds it into `left` and `right` without resetting
    /// beat phase on mid-bar BPM or style changes.
    pub fn process_stereo_block(&mut self, left: &mut [f32], right: &mut [f32], drum: &DrumState) {
        let _ = self.process_stereo_block_with_tone(left, right, drum, 50);
    }

    /// Mono convenience wrapper used by mono DSP paths/tests.
    pub fn process_mono_block(&mut self, samples: &mut [f32], drum: &DrumState) {
        let mut i = 0usize;
        let mut tmp_l = [0.0f32; 64];
        let mut tmp_r = [0.0f32; 64];
        while i < samples.len() {
            let chunk = (samples.len() - i).min(64);
            tmp_l[..chunk].fill(0.0);
            tmp_r[..chunk].fill(0.0);
            self.process_stereo_block(&mut tmp_l[..chunk], &mut tmp_r[..chunk], drum);
            for j in 0..chunk {
                samples[i + j] = (samples[i + j] + 0.5 * (tmp_l[j] + tmp_r[j])).clamp(-1.0, 1.0);
            }
            i += chunk;
        }
    }
}
