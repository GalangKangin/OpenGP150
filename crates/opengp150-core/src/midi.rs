// SPDX-License-Identifier: GPL-3.0-only
// OpenGP150-Core — Clean-room no_std unified MIDI parser, Stomp Mode engine,
// real-time MIDI CC Parameter Mapper, Clock BPM Tracker & MIDI Learn state machine.

use crate::{
    BLOCK_COUNT, BlockParamDesc, PRESET_SLOT_MAX, PRESET_SLOT_MIN, ParamUnit, crc16_modbus,
    norm_to_param, param_to_norm,
};

pub const STOMP_SLOT_COUNT: usize = 12; // 0..2 = Onboard FS A/B, 2..12 = 10 Extra MIDI Stomps
pub const STOMP_TARGET_COUNT: usize = 3; // Up to 3 simultaneous targets per stomp
pub const MIDI_CC_MAP_COUNT: usize = 12; // Up to 12 assignable MIDI CC param maps per preset

pub const PRESET_MIDI_MAGIC: [u8; 4] = *b"PMD1";

/// Physical/virtual MIDI arrival transport.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MidiTransport {
    Usb = 0,
    Ble = 1,
    Trs = 2,
}

impl MidiTransport {
    #[inline]
    pub const fn from_u8(v: u8) -> Self {
        match v {
            1 => Self::Ble,
            2 => Self::Trs,
            _ => Self::Usb,
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::Usb => "USB",
            Self::Ble => "BLE",
            Self::Trs => "TRS",
        }
    }
}

/// Decoded MIDI message (channel or real-time).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MidiMessage {
    NoteOff { ch: u8, note: u8, vel: u8 },
    NoteOn { ch: u8, note: u8, vel: u8 },
    ControlChange { ch: u8, cc: u8, val: u8 },
    ProgramChange { ch: u8, pgm: u8 },
    ChannelPressure { ch: u8, pressure: u8 },
    PitchBend { ch: u8, val14: u16 },
    Clock,
    Start,
    Continue,
    Stop,
}

impl MidiMessage {
    /// Returns the 0-based channel (`0..15`) for channel messages, or `None` for real-time.
    #[inline]
    pub const fn channel(self) -> Option<u8> {
        match self {
            Self::NoteOff { ch, .. }
            | Self::NoteOn { ch, .. }
            | Self::ControlChange { ch, .. }
            | Self::ProgramChange { ch, .. }
            | Self::ChannelPressure { ch, .. }
            | Self::PitchBend { ch, .. } => Some(ch & 0x0F),
            Self::Clock | Self::Start | Self::Continue | Self::Stop => None,
        }
    }

    /// Encodes into raw MIDI status + data bytes for telemetry (`status, d1, d2`).
    #[inline]
    pub const fn raw_triplet(self) -> (u8, u8, u8) {
        match self {
            Self::NoteOff { ch, note, vel } => (0x80 | (ch & 0x0F), note & 0x7F, vel & 0x7F),
            Self::NoteOn { ch, note, vel } => (0x90 | (ch & 0x0F), note & 0x7F, vel & 0x7F),
            Self::ControlChange { ch, cc, val } => (0xB0 | (ch & 0x0F), cc & 0x7F, val & 0x7F),
            Self::ProgramChange { ch, pgm } => (0xC0 | (ch & 0x0F), pgm & 0x7F, 0),
            Self::ChannelPressure { ch, pressure } => (0xD0 | (ch & 0x0F), pressure & 0x7F, 0),
            Self::PitchBend { ch, val14 } => (
                0xE0 | (ch & 0x0F),
                (val14 & 0x7F) as u8,
                ((val14 >> 7) & 0x7F) as u8,
            ),
            Self::Clock => (0xF8, 0, 0),
            Self::Start => (0xFA, 0, 0),
            Self::Continue => (0xFB, 0, 0),
            Self::Stop => (0xFC, 0, 0),
        }
    }
}

/// Stateful `no_std` MIDI byte parser supporting Running Status, System Real-Time interleaving,
/// and non-blocking SysEx boundary tracking.
#[derive(Debug, Clone, Copy)]
pub struct MidiByteParser {
    running_status: u8,
    sys_common_status: u8,
    data0: u8,
    need: u8,
    in_sysex: bool,
}

impl Default for MidiByteParser {
    fn default() -> Self {
        Self::new()
    }
}

impl MidiByteParser {
    pub const fn new() -> Self {
        Self {
            running_status: 0,
            sys_common_status: 0,
            data0: 0,
            need: 0,
            in_sysex: false,
        }
    }

    pub fn reset(&mut self) {
        self.running_status = 0;
        self.sys_common_status = 0;
        self.data0 = 0;
        self.need = 0;
        self.in_sysex = false;
    }

    /// Feeds one byte from a raw MIDI serial/USB/BLE byte stream.
    /// Real-Time messages (`0xF8..0xFF`) are decoded inline without disturbing Running Status or SysEx.
    pub fn feed_byte(&mut self, b: u8) -> Option<MidiMessage> {
        if b >= 0xF8 {
            return match b {
                0xF8 => Some(MidiMessage::Clock),
                0xFA => Some(MidiMessage::Start),
                0xFB => Some(MidiMessage::Continue),
                0xFC => Some(MidiMessage::Stop),
                _ => None,
            };
        }

        if b == 0xF0 {
            self.in_sysex = true;
            self.sys_common_status = 0;
            self.need = 0;
            return None;
        }
        if b == 0xF7 {
            self.in_sysex = false;
            self.sys_common_status = 0;
            self.need = 0;
            return None;
        }

        if (b & 0x80) != 0 {
            self.in_sysex = false;
            if b >= 0xF0 {
                // System Common resets Running Status per MIDI 1.0 spec.
                self.running_status = 0;
                self.sys_common_status = b;
                self.need = match b {
                    0xF1 | 0xF3 => 1,
                    0xF2 => 2,
                    _ => 0,
                };
            } else {
                self.running_status = b;
                self.sys_common_status = 0;
                self.need = match b & 0xF0 {
                    0xC0 | 0xD0 => 1,
                    0x80 | 0x90 | 0xA0 | 0xB0 | 0xE0 => 2,
                    _ => 0,
                };
            }
            return None;
        }

        if self.in_sysex {
            return None;
        }

        // Handle System Common payload bytes and discard.
        if self.sys_common_status != 0 {
            if self.need > 0 {
                self.need -= 1;
                if self.need == 0 {
                    self.sys_common_status = 0;
                }
            }
            return None;
        }

        let st = self.running_status;
        if st < 0x80 {
            return None;
        }
        let kind = st & 0xF0;
        let ch = st & 0x0F;
        match kind {
            0xC0 => Some(MidiMessage::ProgramChange { ch, pgm: b }),
            0xD0 => Some(MidiMessage::ChannelPressure { ch, pressure: b }),
            0x80 | 0x90 | 0xA0 | 0xB0 | 0xE0 => {
                if self.need == 2 || self.need == 0 {
                    self.data0 = b;
                    self.need = 1;
                    None
                } else {
                    self.need = 2; // Keep Running Status ready for subsequent data pairs
                    let d0 = self.data0;
                    match kind {
                        0x80 => Some(MidiMessage::NoteOff {
                            ch,
                            note: d0,
                            vel: b,
                        }),
                        0x90 => {
                            if b == 0 {
                                Some(MidiMessage::NoteOff {
                                    ch,
                                    note: d0,
                                    vel: 0,
                                })
                            } else {
                                Some(MidiMessage::NoteOn {
                                    ch,
                                    note: d0,
                                    vel: b,
                                })
                            }
                        }
                        0xB0 => Some(MidiMessage::ControlChange { ch, cc: d0, val: b }),
                        0xE0 => Some(MidiMessage::PitchBend {
                            ch,
                            val14: (d0 as u16) | ((b as u16) << 7),
                        }),
                        _ => None,
                    }
                }
            }
            _ => None,
        }
    }
}

/// Computes smoothed BPM (`40..=250`) from incoming 24-PPQN MIDI Clock (`0xF8`) pulses.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MidiClockTracker {
    last_tick_ms: u32,
    beat_accum_ms: u32,
    tick_count: u8,
    pub locked_bpm: u16,
    pub active: bool,
}

impl Default for MidiClockTracker {
    fn default() -> Self {
        Self::new()
    }
}

impl MidiClockTracker {
    pub const fn new() -> Self {
        Self {
            last_tick_ms: 0,
            beat_accum_ms: 0,
            tick_count: 0,
            locked_bpm: 0,
            active: false,
        }
    }

    pub fn reset(&mut self) {
        self.last_tick_ms = 0;
        self.beat_accum_ms = 0;
        self.tick_count = 0;
        self.locked_bpm = 0;
        self.active = false;
    }

    /// Feeds one `0xF8` tick arrival timestamp in milliseconds. Returns `Some(bpm)` whenever
    /// a stable tempo measurement updates (`40..=250` BPM).
    pub fn on_clock(&mut self, now_ms: u32) -> Option<u16> {
        if self.last_tick_ms == 0 {
            self.last_tick_ms = now_ms.max(1);
            self.beat_accum_ms = 0;
            self.tick_count = 0;
            return None;
        }
        let dt = now_ms.saturating_sub(self.last_tick_ms);
        self.last_tick_ms = now_ms.max(1);
        // Reject stalled gaps (> 250 ms between 24 PPQN ticks => < 10 BPM)
        if dt == 0 || dt > 250 {
            self.beat_accum_ms = 0;
            self.tick_count = 0;
            self.active = false;
            return None;
        }
        self.beat_accum_ms = self.beat_accum_ms.saturating_add(dt);
        self.tick_count += 1;
        if self.tick_count >= 24 {
            let beat_ms = self.beat_accum_ms;
            self.beat_accum_ms = 0;
            self.tick_count = 0;
            if beat_ms > 0 {
                let raw_bpm = ((60_000u32 + beat_ms / 2) / beat_ms).clamp(40, 250) as u16;
                let smoothed = if self.active && self.locked_bpm >= 40 {
                    ((self.locked_bpm as u32 * 3 + raw_bpm as u32 + 2) / 4) as u16
                } else {
                    raw_bpm
                };
                self.locked_bpm = smoothed.clamp(40, 250);
                self.active = true;
                return Some(self.locked_bpm);
            }
        }
        None
    }

    /// Expires lock cleanly if clock stops for > 1.5 s.
    pub fn expire_if_stale(&mut self, now_ms: u32) {
        if self.active && now_ms.wrapping_sub(self.last_tick_ms) > 1500 {
            self.active = false;
        }
    }
}

/// Target action executed when a Stomp slot triggers.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StompTargetKind {
    None = 0,
    BlockBypass = 1,
    AmpMixAB = 2,
    AmpModeSwitch = 3,
    TapTempo = 4,
    Tuner = 5,
    TogglePatchStompMode = 6,
    PresetUp = 7,
    PresetDown = 8,
    DrumToggle = 9,
    SceneSelect = 10,
    SceneNext = 11,
    ScenePrev = 12,
    LooperRecPlay = 13,
    LooperStop = 14,
    MultiBlockBypass = 15,
    SlotABSwap = 16,
    LooperUndoClear = 17,
}

impl StompTargetKind {
    #[inline]
    pub const fn from_u8(v: u8) -> Self {
        match v {
            1 => Self::BlockBypass,
            2 => Self::AmpMixAB,
            3 => Self::AmpModeSwitch,
            4 => Self::TapTempo,
            5 => Self::Tuner,
            6 => Self::TogglePatchStompMode,
            7 => Self::PresetUp,
            8 => Self::PresetDown,
            9 => Self::DrumToggle,
            10 => Self::SceneSelect,
            11 => Self::SceneNext,
            12 => Self::ScenePrev,
            13 => Self::LooperRecPlay,
            14 => Self::LooperStop,
            15 => Self::MultiBlockBypass,
            16 => Self::SlotABSwap,
            17 => Self::LooperUndoClear,
            _ => Self::None,
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::None => "None",
            Self::BlockBypass => "Block Bypass",
            Self::AmpMixAB => "Amp Mix A/B",
            Self::AmpModeSwitch => "Block Mode",
            Self::TapTempo => "Tap Tempo",
            Self::Tuner => "Tuner",
            Self::TogglePatchStompMode => "Patch/Stomp",
            Self::PresetUp => "Preset +",
            Self::PresetDown => "Preset -",
            Self::DrumToggle => "Drum On/Off",
            Self::SceneSelect => "Scene S1-S4",
            Self::SceneNext => "Scene +",
            Self::ScenePrev => "Scene -",
            Self::LooperRecPlay => "Loop Rec/Ply",
            Self::LooperStop => "Loop Stop",
            Self::MultiBlockBypass => "Multi-Block",
            Self::SlotABSwap => "A/B Swap",
            Self::LooperUndoClear => "Loop Clear",
        }
    }
}

/// Single target entry inside a Stomp slot (up to 3 targets per stomp).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct StompTarget {
    pub kind: u8,    // StompTargetKind as u8
    pub slot: u8,    // 0..11
    pub param: u8,   // 0..14 (for AmpModeSwitch)
    pub invert: bool,
}

impl StompTarget {
    pub const WIRE_LEN: usize = 4;

    pub const fn empty() -> Self {
        Self {
            kind: 0,
            slot: 0,
            param: 0,
            invert: false,
        }
    }

    pub fn encode(&self, out: &mut [u8]) {
        if out.len() < Self::WIRE_LEN {
            return;
        }
        out[0] = self.kind.min(17);
        out[1] = self.slot.min((BLOCK_COUNT - 1) as u8);
        out[2] = self.param.min((crate::MAX_SLOT_PARAMS - 1) as u8);
        out[3] = u8::from(self.invert);
    }

    pub fn decode(bytes: &[u8]) -> Self {
        Self {
            kind: bytes.first().copied().unwrap_or(0).min(17),
            slot: bytes
                .get(1)
                .copied()
                .unwrap_or(0)
                .min((BLOCK_COUNT - 1) as u8),
            param: bytes
                .get(2)
                .copied()
                .unwrap_or(0)
                .min((crate::MAX_SLOT_PARAMS - 1) as u8),
            invert: bytes.get(3).copied().unwrap_or(0) != 0,
        }
    }
}

/// Assignable Stomp slot (2 onboard FS A/B + 10 external MIDI Stomps = 12 total).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StompAssign {
    pub enabled: bool,
    pub trigger_kind: u8, // 0=HW FS (slots 0..2), 1=MIDI CC, 2=MIDI Note
    pub midi_ch: u8,      // 0=Omni, 1..=16
    pub trigger_num: u8,  // 0..=127 (CC# or Note#)
    pub behavior: u8,     // 0=LatchToggle, 1=MomentaryHold, 2=CcThreshold (>=64 ON / <64 OFF)
    pub led_color: u8,    // 0=AutoCat, 1=Red, 2=Green, 3=Amber, 4=Blue, 5=Magenta, 6=Cyan, 7=White
    pub block_mask: u16,  // 12-bit FX slot mask for MultiBlockBypass (`out[6..8]` LE, 0x0FFF)
    pub targets: [StompTarget; STOMP_TARGET_COUNT],
}

impl Default for StompAssign {
    fn default() -> Self {
        Self::zeroed()
    }
}

impl StompAssign {
    pub const WIRE_LEN: usize = 20;

    pub const fn zeroed() -> Self {
        Self {
            enabled: false,
            trigger_kind: 1,
            midi_ch: 0,
            trigger_num: 0,
            behavior: 0,
            led_color: 0,
            block_mask: 0,
            targets: [StompTarget::empty(); STOMP_TARGET_COUNT],
        }
    }

    pub fn encode(&self, out: &mut [u8]) {
        if out.len() < Self::WIRE_LEN {
            return;
        }
        out[..Self::WIRE_LEN].fill(0);
        out[0] = u8::from(self.enabled);
        out[1] = self.trigger_kind.min(2);
        out[2] = self.midi_ch.min(16);
        out[3] = self.trigger_num & 0x7F;
        out[4] = self.behavior.min(2);
        out[5] = self.led_color.min(crate::FS_LED_MAX);
        let mask_bytes = (self.block_mask & 0x0FFF).to_le_bytes();
        out[6] = mask_bytes[0];
        out[7] = mask_bytes[1];
        for (i, t) in self.targets.iter().enumerate() {
            t.encode(&mut out[8 + i * StompTarget::WIRE_LEN..8 + (i + 1) * StompTarget::WIRE_LEN]);
        }
    }

    pub fn decode(bytes: &[u8]) -> Option<Self> {
        if bytes.len() < Self::WIRE_LEN {
            return None;
        }
        let mut targets = [StompTarget::empty(); STOMP_TARGET_COUNT];
        for (i, t) in targets.iter_mut().enumerate() {
            *t = StompTarget::decode(&bytes[8 + i * StompTarget::WIRE_LEN..]);
        }
        Some(Self {
            enabled: bytes[0] != 0,
            trigger_kind: bytes[1].min(2),
            midi_ch: bytes[2].min(16),
            trigger_num: bytes[3] & 0x7F,
            behavior: bytes[4].min(2),
            led_color: bytes[5].min(crate::FS_LED_MAX),
            block_mask: u16::from_le_bytes([bytes[6], bytes[7]]) & 0x0FFF,
            targets,
        })
    }
}

/// Real-time MIDI CC -> Block Parameter map (`MIDI_CC_MAP_COUNT = 12` per preset).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MidiCcParamMap {
    pub enabled: bool,
    pub cc_num: u8,     // 0..=127 MSB (or 7-bit CC)
    pub cc_lsb: u8,     // 0xFF = 7-bit, 0..=127 = 14-bit CC LSB
    pub midi_ch: u8,    // 0 = Omni, 1..=16
    pub block_slot: u8, // 0..11, 0xFE = Global Master Vol, 0xFF = Global Input Gain
    pub param_idx: u8,  // 0..14
    pub min_pct: u8,    // 0..=100
    pub max_pct: u8,    // 0..=100
    pub curve: u8,      // 0 = Linear, 1 = Log, 2 = Exp
    pub invert: bool,
    pub mode: u8,       // 0 = Absolute, 1 = Relative Twos-Comp, 2 = Relative Offset64
}

impl Default for MidiCcParamMap {
    fn default() -> Self {
        Self::zeroed()
    }
}

impl MidiCcParamMap {
    pub const WIRE_LEN: usize = 12;
    pub const SLOT_GLOBAL_PARAM: u8 = 0xFB;
    pub const SLOT_LOOPER_LEVEL: u8 = 0xFC;
    pub const SLOT_SCENE_SELECT: u8 = 0xFD;
    pub const SLOT_GLOBAL_VOL: u8 = 0xFE;
    pub const SLOT_GLOBAL_INPUT: u8 = 0xFF;

    pub const fn zeroed() -> Self {
        Self {
            enabled: false,
            cc_num: 16,
            cc_lsb: 0xFF,
            midi_ch: 0,
            block_slot: 0,
            param_idx: 0,
            min_pct: 0,
            max_pct: 100,
            curve: 0,
            invert: false,
            mode: 0,
        }
    }

    pub fn encode(&self, out: &mut [u8]) {
        if out.len() < Self::WIRE_LEN {
            return;
        }
        out[0] = u8::from(self.enabled);
        out[1] = self.cc_num & 0x7F;
        out[2] = if self.cc_lsb == 0xFF {
            0xFF
        } else {
            self.cc_lsb & 0x7F
        };
        out[3] = self.midi_ch.min(16);
        out[4] = if self.block_slot >= Self::SLOT_GLOBAL_PARAM {
            self.block_slot
        } else {
            self.block_slot.min((BLOCK_COUNT - 1) as u8)
        };
        out[5] = self.param_idx.min((crate::MAX_SLOT_PARAMS - 1) as u8);
        out[6] = self.min_pct.min(100);
        out[7] = self.max_pct.min(100);
        out[8] = self.curve.min(2);
        out[9] = u8::from(self.invert);
        out[10] = self.mode.min(2);
        out[11] = 0;
    }

    pub fn decode(bytes: &[u8]) -> Option<Self> {
        if bytes.len() < Self::WIRE_LEN {
            return None;
        }
        let block_slot = if bytes[4] >= Self::SLOT_GLOBAL_PARAM {
            bytes[4]
        } else {
            bytes[4].min((BLOCK_COUNT - 1) as u8)
        };
        Some(Self {
            enabled: bytes[0] != 0,
            cc_num: bytes[1] & 0x7F,
            cc_lsb: if bytes[2] == 0xFF { 0xFF } else { bytes[2] & 0x7F },
            midi_ch: bytes[3].min(16),
            block_slot,
            param_idx: bytes[5].min((crate::MAX_SLOT_PARAMS - 1) as u8),
            min_pct: bytes[6].min(100),
            max_pct: bytes[7].min(100),
            curve: bytes[8].min(2),
            invert: bytes[9] != 0,
            mode: bytes[10].min(2),
        })
    }

    /// Shapes normalized `0.0..=1.0` CC value with curve (`Linear/Log/Exp`), `invert`, and `min_pct..=max_pct`.
    #[inline]
    pub fn shape_norm(&self, raw_norm: f32) -> f32 {
        let mut x = raw_norm.clamp(0.0, 1.0);
        if self.invert {
            x = 1.0 - x;
        }
        let curved = match self.curve {
            1 => {
                // Audio logarithmic feel
                let x2 = x * x;
                (0.25 * x + 0.75 * x2 * x).clamp(0.0, 1.0)
            }
            2 => {
                // Fast exponential swell
                let inv = 1.0 - x;
                (1.0 - inv * inv * inv).clamp(0.0, 1.0)
            }
            _ => x,
        };
        let lo = (self.min_pct.min(100) as f32) * 0.01;
        let hi = (self.max_pct.min(100) as f32) * 0.01;
        (lo + (hi - lo) * curved).clamp(0.0, 1.0)
    }

    /// Evaluates absolute 7-bit (`0..=127`) or 14-bit (`0..=16383`) CC into a physical parameter value.
    pub fn eval_absolute(&self, desc: &BlockParamDesc, val: u16, is_14bit: bool) -> f32 {
        let denom = if is_14bit { 16383.0 } else { 127.0 };
        let raw_norm = (val as f32 / denom).clamp(0.0, 1.0);
        let t = self.shape_norm(raw_norm);
        if is_discrete_unit(desc.unit) {
            let max_i = (desc.max - desc.min).max(0.0);
            let step_i = (((t * max_i) + 0.5) as i32) as f32;
            (desc.min + step_i).clamp(desc.min, desc.max)
        } else {
            norm_to_param(desc, t)
        }
    }

    /// Evaluates relative encoder byte (`mode = 1` Twos-Comp `1..63=+delta, 65..127=-(128-val)`
    /// or `mode = 2` Offset-64 `val - 64`) starting from current physical parameter value.
    pub fn eval_relative(&self, desc: &BlockParamDesc, cur_val: f32, cc_val: u8) -> f32 {
        let raw_delta: i32 = match self.mode {
            1 => {
                let v = cc_val & 0x7F;
                if v == 0 || v == 64 {
                    0
                } else if v < 64 {
                    v as i32
                } else {
                    (v as i32) - 128
                }
            }
            2 => (cc_val & 0x7F) as i32 - 64,
            _ => 0,
        };
        if raw_delta == 0 {
            return cur_val.clamp(desc.min, desc.max);
        }
        let delta = if self.invert { -raw_delta } else { raw_delta };
        if is_discrete_unit(desc.unit) {
            let cur_i = ((cur_val.clamp(desc.min, desc.max) - desc.min) + 0.5) as i32;
            let sign = if delta > 0 { 1 } else { -1 };
            let next_i = (cur_i + sign).clamp(0, (desc.max - desc.min) as i32);
            (desc.min + next_i as f32).clamp(desc.min, desc.max)
        } else {
            // Step normalized [0..1] value by 1/127 per relative detent while preserving min/max bounds & Log taper
            let lo = (self.min_pct.min(100) as f32) * 0.01;
            let hi = (self.max_pct.min(100) as f32) * 0.01;
            let cur_t = param_to_norm(desc, cur_val);
            let min_eff = lo.min(hi);
            let max_eff = lo.max(hi);
            let next_t = (cur_t + (delta as f32) / 127.0).clamp(min_eff, max_eff);
            norm_to_param(desc, next_t)
        }
    }
}

/// Returns true for stepped/enum parameters that should snap cleanly rather than smooth-glide.
#[inline]
pub const fn is_discrete_unit(unit: ParamUnit) -> bool {
    !matches!(
        unit,
        ParamUnit::Percent
            | ParamUnit::Ms
            | ParamUnit::Hz
            | ParamUnit::Db
            | ParamUnit::Dbu
            | ParamUnit::Ratio
            | ParamUnit::Degrees
            | ParamUnit::Q
            | ParamUnit::Decimal1
            | ParamUnit::Plain
    )
}

/// Complete per-preset Stomp + MIDI CC configuration persisted alongside each preset (`WIRE_LEN = 392 B`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PresetMidiConfig {
    pub stomps: [StompAssign; STOMP_SLOT_COUNT],
    pub cc_maps: [MidiCcParamMap; MIDI_CC_MAP_COUNT],
}

impl Default for PresetMidiConfig {
    fn default() -> Self {
        Self::defaults()
    }
}

impl PresetMidiConfig {
    pub const WIRE_LEN: usize =
        8 + STOMP_SLOT_COUNT * StompAssign::WIRE_LEN + MIDI_CC_MAP_COUNT * MidiCcParamMap::WIRE_LEN; // 8 + 240 + 144 = 392 B

    pub const fn zeroed() -> Self {
        Self {
            stomps: [StompAssign::zeroed(); STOMP_SLOT_COUNT],
            cc_maps: [MidiCcParamMap::zeroed(); MIDI_CC_MAP_COUNT],
        }
    }

    pub const fn defaults() -> Self {
        let mut stomps = [StompAssign::zeroed(); STOMP_SLOT_COUNT];
        // Stomp 0 = Onboard FS A -> toggle Slot 2 (DST)
        stomps[0].enabled = true;
        stomps[0].trigger_kind = 0; // Hardware FS A
        stomps[0].trigger_num = 0;
        stomps[0].led_color = 3; // Amber
        stomps[0].targets[0] = StompTarget {
            kind: StompTargetKind::BlockBypass as u8,
            slot: 2,
            param: 0,
            invert: false,
        };
        // Stomp 1 = Onboard FS B -> toggle Slot 8 (DLY)
        stomps[1].enabled = true;
        stomps[1].trigger_kind = 0; // Hardware FS B
        stomps[1].trigger_num = 1;
        stomps[1].led_color = 4; // Blue
        stomps[1].targets[0] = StompTarget {
            kind: StompTargetKind::BlockBypass as u8,
            slot: 8,
            param: 0,
            invert: false,
        };
        // Stomps 2..9 = Default Extra MIDI Stomps (CC 20..27 -> COM/DST/AMP/MOD/DLY/RVB/Tap/Tuner)
        let pre_slots: [(u8, u8, u8); 8] = [
            (20, StompTargetKind::BlockBypass as u8, 0), // CC20 -> PRE/COMP
            (21, StompTargetKind::BlockBypass as u8, 2), // CC21 -> DST
            (22, StompTargetKind::BlockBypass as u8, 4), // CC22 -> AMP
            (23, StompTargetKind::BlockBypass as u8, 9), // CC23 -> MOD
            (24, StompTargetKind::BlockBypass as u8, 8), // CC24 -> DLY
            (25, StompTargetKind::BlockBypass as u8, 10), // CC25 -> RVB
            (26, StompTargetKind::TapTempo as u8, 8),    // CC26 -> Tap Tempo
            (27, StompTargetKind::Tuner as u8, 0),       // CC27 -> Tuner
        ];
        let mut idx = 0;
        while idx < pre_slots.len() {
            let (cc, kind, slot) = pre_slots[idx];
            stomps[2 + idx].enabled = true;
            stomps[2 + idx].trigger_kind = 1; // MIDI CC
            stomps[2 + idx].midi_ch = 0; // Omni
            stomps[2 + idx].trigger_num = cc;
            stomps[2 + idx].behavior = 0; // LatchToggle
            stomps[2 + idx].targets[0] = StompTarget {
                kind,
                slot,
                param: 0,
                invert: false,
            };
            idx += 1;
        }
        // Stomps 10..12 pre-assigned CCs 28..29 (disabled until user enables/learns)
        stomps[10].trigger_num = 28;
        stomps[11].trigger_num = 29;

        Self {
            stomps,
            cc_maps: [MidiCcParamMap::zeroed(); MIDI_CC_MAP_COUNT],
        }
    }

    /// Configures external MIDI slots `SW A..SW D` (`stomps[2..6]`, `CC#20..23`) for
    /// 4-switch live control (`Tuner`, `Tap Tempo`, `AMP <-> NAM` exclusive swap, `DLY + RVB` toggle).
    pub fn apply_four_switch_template(&mut self) {
        let make_sw = |cc: u8, led: u8, mask: u16, t0: StompTarget| {
            let mut st = StompAssign::zeroed();
            st.enabled = true;
            st.trigger_kind = 1;
            st.midi_ch = 0;
            st.trigger_num = cc;
            st.behavior = 0; // Toggle on Press
            st.led_color = led;
            st.block_mask = mask & 0x0FFF;
            st.targets[0] = t0;
            st
        };
        // SW A = CC#20 Tuner
        self.stomps[2] = make_sw(
            20,
            3, // Amber
            0,
            StompTarget { kind: StompTargetKind::Tuner as u8, slot: 0, param: 0, invert: false },
        );
        // SW B = CC#21 Tap Tempo
        self.stomps[3] = make_sw(
            21,
            6, // Cyan
            0,
            StompTarget { kind: StompTargetKind::TapTempo as u8, slot: 9, param: 0, invert: false },
        );
        // SW C = CC#22 AMP (slot 4) <-> NAM (slot 3) A/B Swap
        self.stomps[4] = make_sw(
            22,
            1, // Red
            0,
            StompTarget { kind: StompTargetKind::SlotABSwap as u8, slot: 4, param: 3, invert: false },
        );
        // SW D = CC#23 DLY (slot 9) + RVB (slot 10) Multi-Toggle
        self.stomps[5] = make_sw(
            23,
            4, // Blue
            (1u16 << 9) | (1u16 << 10),
            StompTarget {
                kind: StompTargetKind::MultiBlockBypass as u8,
                slot: 9,
                param: 0,
                invert: false,
            },
        );
    }

    pub fn encode(&self, out: &mut [u8; Self::WIRE_LEN]) {
        out.fill(0);
        out[0..4].copy_from_slice(&PRESET_MIDI_MAGIC);
        out[4] = 1; // version
        let mut off = 8usize;
        for s in &self.stomps {
            s.encode(&mut out[off..off + StompAssign::WIRE_LEN]);
            off += StompAssign::WIRE_LEN;
        }
        for m in &self.cc_maps {
            m.encode(&mut out[off..off + MidiCcParamMap::WIRE_LEN]);
            off += MidiCcParamMap::WIRE_LEN;
        }
        let crc = crc16_modbus(&out[8..]);
        out[6..8].copy_from_slice(&crc.to_le_bytes());
    }

    pub fn decode(bytes: &[u8]) -> Option<Self> {
        if bytes.len() < Self::WIRE_LEN || bytes[0..4] != PRESET_MIDI_MAGIC {
            return None;
        }
        let expected_crc = u16::from_le_bytes([bytes[6], bytes[7]]);
        if crc16_modbus(&bytes[8..Self::WIRE_LEN]) != expected_crc {
            return None;
        }
        let mut cfg = Self::zeroed();
        let mut off = 8usize;
        for s in &mut cfg.stomps {
            *s = StompAssign::decode(&bytes[off..off + StompAssign::WIRE_LEN])?;
            off += StompAssign::WIRE_LEN;
        }
        for m in &mut cfg.cc_maps {
            *m = MidiCcParamMap::decode(&bytes[off..off + MidiCcParamMap::WIRE_LEN])?;
            off += MidiCcParamMap::WIRE_LEN;
        }
        Some(cfg)
    }
}

/// Interactive one-tap MIDI Learn state machine.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MidiLearnState {
    Idle,
    ArmedStomp { slot: u8 },
    ArmedParam { map_idx: u8, block_slot: u8, param_idx: u8 },
    Captured {
        mode: u8, // 1=Stomp, 2=Param
        slot_or_map: u8,
        block_slot: u8,
        param_idx: u8,
        transport: MidiTransport,
        ch: u8, // 1..=16
        num: u8,
        is_note: bool,
    },
}

impl Default for MidiLearnState {
    fn default() -> Self {
        Self::Idle
    }
}

impl MidiLearnState {
    pub const WIRE_LEN: usize = 8;

    pub fn encode(&self, out: &mut [u8; Self::WIRE_LEN]) {
        out.fill(0);
        match *self {
            Self::Idle => {}
            Self::ArmedStomp { slot } => {
                out[0] = 1;
                out[1] = slot;
            }
            Self::ArmedParam {
                map_idx,
                block_slot,
                param_idx,
            } => {
                out[0] = 2;
                out[1] = map_idx;
                out[2] = block_slot;
                out[3] = param_idx;
            }
            Self::Captured {
                mode,
                slot_or_map,
                block_slot,
                param_idx,
                transport,
                ch,
                num,
                is_note,
            } => {
                out[0] = 3;
                out[1] = slot_or_map;
                out[2] = block_slot;
                out[3] = param_idx;
                out[4] = ch;
                out[5] = num & 0x7F;
                out[6] = ((transport as u8) & 0x03)
                    | (u8::from(is_note) << 2)
                    | ((mode & 0x03) << 4);
            }
        }
    }

    pub fn decode(bytes: &[u8]) -> Option<Self> {
        if bytes.len() < Self::WIRE_LEN {
            return None;
        }
        Some(match bytes[0] {
            1 => Self::ArmedStomp { slot: bytes[1] },
            2 => Self::ArmedParam {
                map_idx: bytes[1],
                block_slot: bytes[2],
                param_idx: bytes[3],
            },
            3 => {
                let flags = bytes[6];
                Self::Captured {
                    mode: (flags >> 4) & 0x03,
                    slot_or_map: bytes[1],
                    block_slot: bytes[2],
                    param_idx: bytes[3],
                    transport: MidiTransport::from_u8(flags & 0x03),
                    ch: bytes[4].clamp(1, 16),
                    num: bytes[5] & 0x7F,
                    is_note: (flags & 0x04) != 0,
                }
            }
            _ => Self::Idle,
        })
    }
}

/// Live MIDI monitor & telemetry payload for `CMD_CUSTOM_MIDI_DIAG` (`0x330EF`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct MidiDiagSnapshot {
    pub usb_midi_rx: u32,
    pub ble_midi_rx: u32,
    pub trs_midi_rx: u32,
    pub usb_midi_tx: u32,
    pub last_transport: u8,
    pub last_status: u8,
    pub last_d1: u8,
    pub last_d2: u8,
    pub midi_ch: u8,
    pub midi_in_source: u8,
    pub jack_mode: u8,
    pub footswitch_mode: u8,
    pub stomp_active_mask: u16,
    pub clock_bpm: u16,
    pub clock_locked: bool,
    pub bank_msb: u8,
    pub learn_wire: [u8; 8],
}

impl MidiDiagSnapshot {
    pub const WIRE_LEN: usize = 36;

    pub const fn zeroed() -> Self {
        Self {
            usb_midi_rx: 0,
            ble_midi_rx: 0,
            trs_midi_rx: 0,
            usb_midi_tx: 0,
            last_transport: 0,
            last_status: 0,
            last_d1: 0,
            last_d2: 0,
            midi_ch: 0,
            midi_in_source: 3,
            jack_mode: 0,
            footswitch_mode: 0,
            stomp_active_mask: 0,
            clock_bpm: 0,
            clock_locked: false,
            bank_msb: 0,
            learn_wire: [0; 8],
        }
    }

    pub fn encode(&self, out: &mut [u8; Self::WIRE_LEN]) {
        out.fill(0);
        out[0..4].copy_from_slice(&self.usb_midi_rx.to_le_bytes());
        out[4..8].copy_from_slice(&self.ble_midi_rx.to_le_bytes());
        out[8..12].copy_from_slice(&self.trs_midi_rx.to_le_bytes());
        out[12..16].copy_from_slice(&self.usb_midi_tx.to_le_bytes());
        out[16] = self.last_transport;
        out[17] = self.last_status;
        out[18] = self.last_d1;
        out[19] = self.last_d2;
        out[20] = self.midi_ch;
        out[21] = self.midi_in_source;
        out[22] = self.jack_mode;
        out[23] = self.footswitch_mode;
        out[24..26].copy_from_slice(&self.stomp_active_mask.to_le_bytes());
        out[26..28].copy_from_slice(&self.clock_bpm.to_le_bytes());
        out[28] = u8::from(self.clock_locked) | ((self.bank_msb & 1) << 1);
        out[29..36].copy_from_slice(&self.learn_wire[..7]);
    }

    pub fn decode(bytes: &[u8]) -> Option<Self> {
        if bytes.len() < Self::WIRE_LEN {
            return None;
        }
        let mut learn_wire = [0u8; 8];
        learn_wire[..7].copy_from_slice(&bytes[29..36]);
        Some(Self {
            usb_midi_rx: u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]),
            ble_midi_rx: u32::from_le_bytes([bytes[4], bytes[5], bytes[6], bytes[7]]),
            trs_midi_rx: u32::from_le_bytes([bytes[8], bytes[9], bytes[10], bytes[11]]),
            usb_midi_tx: u32::from_le_bytes([bytes[12], bytes[13], bytes[14], bytes[15]]),
            last_transport: bytes[16],
            last_status: bytes[17],
            last_d1: bytes[18],
            last_d2: bytes[19],
            midi_ch: bytes[20],
            midi_in_source: bytes[21],
            jack_mode: bytes[22],
            footswitch_mode: bytes[23],
            stomp_active_mask: u16::from_le_bytes([bytes[24], bytes[25]]),
            clock_bpm: u16::from_le_bytes([bytes[26], bytes[27]]),
            clock_locked: (bytes[28] & 1) != 0,
            bank_msb: (bytes[28] >> 1) & 1,
            learn_wire,
        })
    }
}

/// Checks if a MIDI channel filter (`0 = Omni`, `1..=16`) matches a 0-based channel (`0..=15`).
#[inline]
pub const fn channel_matches(filter: u8, msg_ch0: u8) -> bool {
    filter == 0 || (msg_ch0 & 0x0F) + 1 == filter
}

/// Checks whether an incoming transport is allowed by `global.midi_in_source`
/// (`0 = TRS`, `1 = USB`, `2 = BLE`, `3 = All`).
#[inline]
pub const fn transport_allowed(source_setting: u8, transport: MidiTransport) -> bool {
    match source_setting {
        0 => matches!(transport, MidiTransport::Trs),
        1 => matches!(transport, MidiTransport::Usb),
        2 => matches!(transport, MidiTransport::Ble),
        _ => true,
    }
}

/// Converts a `(bank_msb, pc_0_to_127)` pair into a clamped 1-based GP-150 preset slot (`1..=99`).
/// Bank 0: `PC 0..98` -> `P001..P099` (`PC >= 99` wraps/clamps safely); Bank 1+: offset `+128` clamped to `1..=99`.
#[inline]
pub const fn bank_pc_to_preset_slot(bank_msb: u8, pc: u8) -> u16 {
    let raw_idx = ((bank_msb as u16) * 128) + (pc as u16) + 1;
    if raw_idx < PRESET_SLOT_MIN {
        PRESET_SLOT_MIN
    } else if raw_idx > PRESET_SLOT_MAX {
        PRESET_SLOT_MAX
    } else {
        raw_idx
    }
}

/// Runtime MIDI routing state held by `FwNode` (bank latches, 14-bit CC MSB, clock BPM, Learn).
#[derive(Debug, Clone, Copy)]
pub struct MidiRouter {
    pub bank_msb: u8,
    pub bank_lsb: u8,
    pub cc_msb_cache: [u8; 32], // Stores latest CC 0..31 MSB per channel? Shared 0..31 suffices for CC0..31->32..63 pairs
    pub clock: MidiClockTracker,
    pub learn: MidiLearnState,
    pub stomp_latched: u16, // Bitmask of current logical state for 12 stomps
    pub usb_rx_cnt: u32,
    pub ble_rx_cnt: u32,
    pub trs_rx_cnt: u32,
    pub usb_tx_cnt: u32,
    pub last_transport: u8,
    pub last_status: u8,
    pub last_d1: u8,
    pub last_d2: u8,
}

impl Default for MidiRouter {
    fn default() -> Self {
        Self::new()
    }
}

impl MidiRouter {
    pub const fn new() -> Self {
        Self {
            bank_msb: 0,
            bank_lsb: 0,
            cc_msb_cache: [0; 32],
            clock: MidiClockTracker::new(),
            learn: MidiLearnState::Idle,
            stomp_latched: 0,
            usb_rx_cnt: 0,
            ble_rx_cnt: 0,
            trs_rx_cnt: 0,
            usb_tx_cnt: 0,
            last_transport: 0,
            last_status: 0,
            last_d1: 0,
            last_d2: 0,
        }
    }

    pub fn record_rx(&mut self, transport: MidiTransport, msg: MidiMessage) {
        match transport {
            MidiTransport::Usb => self.usb_rx_cnt = self.usb_rx_cnt.wrapping_add(1),
            MidiTransport::Ble => self.ble_rx_cnt = self.ble_rx_cnt.wrapping_add(1),
            MidiTransport::Trs => self.trs_rx_cnt = self.trs_rx_cnt.wrapping_add(1),
        }
        let (st, d1, d2) = msg.raw_triplet();
        if !matches!(msg, MidiMessage::Clock) || self.last_status == 0 {
            self.last_transport = transport as u8;
            self.last_status = st;
            self.last_d1 = d1;
            self.last_d2 = d2;
        }
    }
}
