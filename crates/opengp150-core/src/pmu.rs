// SPDX-License-Identifier: GPL-3.0-only
// OpenGP150-Core — Clean-room Ch641 USB-C PD / Battery PMU protocol state machine (LPUART5 @ 115,200 bps).
//
// Reverse-engineered from stock GP-150 V1.1.1 (`0x1dc40..0x1de1c`, `0x1915c..0x1919c`, `0x300f0..0x30144`):
// - Frame format: `[csum, cmd, payload_len, type_byte, payload[0..payload_len]]`
//   where `csum = 0xFF ^ XOR(bytes[1..4 + payload_len])`.
// - Outgoing requests use `type_byte = 0x1F`.
// - Incoming ACKs use `type_byte = 0x01` (or `cmd | 0x80`), NAKs use `type_byte = 0x02`.
// - Stock firmware enforces a 1-in-flight ACK-verified command queue (10 ms tick, 200 ms retry up to 5x)
//   and polls status (`cmd = 0x0F`, 0-byte payload) every 500 ms when idle.
// - USB power mode command sequences:
//   * Mode 0 (Charge):   `(0x81, 0)` -> wait ACK -> `(0x82, 1)` -> wait ACK
//   * Mode 1 (No Power): `(0x81, 0)` -> wait ACK -> `(0x82, 0)` -> wait ACK
//   * Mode 2 (Reverse):  `(0x81, 1)` -> wait ACK

/// Reference 1S Li-ion (`4.20 V`, `3000 mAh`, `R_int ~ 110 mOhm`) OCV-to-SoC lookup table.
pub const LIION_OCV_LUT: [(u16, u8); 21] = [
    (3400, 0),
    (3610, 5),
    (3690, 10),
    (3710, 15),
    (3730, 20),
    (3750, 25),
    (3770, 30),
    (3790, 35),
    (3800, 40),
    (3820, 45),
    (3840, 50),
    (3850, 55),
    (3870, 60),
    (3910, 65),
    (3950, 70),
    (3980, 75),
    (4020, 80),
    (4080, 85),
    (4110, 90),
    (4150, 95),
    (4200, 100),
];

/// 12-point loaded 1S Li-ion (`4.20 V`, `3000 mAh`) discharge terminal-voltage LUT under GP-150 load.
pub const LIION_LOADED_LUT: [(u16, u8); 12] = [
    (3250, 0),
    (3420, 5),
    (3540, 10),
    (3630, 20),
    (3690, 30),
    (3740, 40),
    (3790, 50),
    (3850, 60),
    (3920, 70),
    (4000, 80),
    (4080, 90),
    (4160, 100),
];

/// Typical internal resistance of the GP-150 1S 3000 mAh Li-ion pack (milliohms).
pub const DEFAULT_PACK_R_INT_MOHM: i32 = 110;

/// Sentinel for `chg_ma` wire telemetry when hardware has no current-sense readout (CH641 is PD-only).
pub const CHG_MA_UNAVAILABLE: i16 = i16::MIN;

fn interp_lut_mv_to_pct(lut: &[(u16, u8)], mv: u16) -> u8 {
    if mv <= lut[0].0 {
        return 0;
    }
    let last = lut[lut.len() - 1];
    if mv >= last.0 {
        return 100;
    }
    for w in lut.windows(2) {
        let (v0, p0) = w[0];
        let (v1, p1) = w[1];
        if mv >= v0 && mv <= v1 {
            let dv = (v1 - v0) as u32;
            let dp = (p1 - p0) as u32;
            let frac = ((mv - v0) as u32 * dp + dv / 2) / dv;
            return p0 + frac as u8;
        }
    }
    100
}

fn interp_lut_pct_to_mv(lut: &[(u16, u8)], pct: u8) -> u16 {
    if pct == 0 {
        return lut[0].0;
    }
    if pct >= 100 {
        return lut[lut.len() - 1].0;
    }
    for w in lut.windows(2) {
        let (v0, p0) = w[0];
        let (v1, p1) = w[1];
        if pct >= p0 && pct <= p1 {
            let dp = (p1 - p0) as u32;
            let dv = (v1 - v0) as u32;
            let off = ((pct - p0) as u32 * dv + dp / 2) / dp;
            return v0 + off as u16;
        }
    }
    lut[lut.len() - 1].0
}

/// Linearly interpolates resting open-circuit voltage `ocv_mv` into `0..=100%` SoC.
pub fn ocv_mv_to_soc_pct(ocv_mv: u16) -> u8 {
    interp_lut_mv_to_pct(&LIION_OCV_LUT, ocv_mv)
}

/// Inverse lookup: returns the resting `V_ocv` (mV) corresponding to `soc_pct` (`0..=100`).
pub fn ocv_mv_for_soc_pct(soc_pct: u8) -> u16 {
    interp_lut_pct_to_mv(&LIION_OCV_LUT, soc_pct)
}

/// Linearly interpolates loaded terminal battery voltage `mv` into `0..=100%` SoC.
pub fn loaded_mv_to_soc_pct(mv: u16) -> u8 {
    interp_lut_mv_to_pct(&LIION_LOADED_LUT, mv)
}

/// Inverse lookup: returns the loaded terminal voltage (mV) for `soc_pct` (`0..=100`).
pub fn loaded_mv_for_soc_pct(soc_pct: u8) -> u16 {
    interp_lut_pct_to_mv(&LIION_LOADED_LUT, soc_pct)
}

/// Compensates measured terminal voltage for battery IR drop (`I * R_int`) or charge/discharge state offsets.
pub fn compensate_ocv_mv(
    meas_mv: u16,
    chg_ma: Option<i16>,
    chg_active: bool,
    chg_done: bool,
    r_int_mohm: i32,
) -> u16 {
    let ocv_i32 = if let Some(i_ma) = chg_ma {
        meas_mv as i32 - (i_ma as i32 * r_int_mohm) / 1000
    } else if chg_active && !chg_done {
        if meas_mv <= 4080 {
            meas_mv as i32 - 140
        } else {
            let cv_span = (meas_mv.min(4200) - 4080) as i32;
            let ir_drop = (140 - (cv_span * 125) / 120).clamp(15, 140);
            meas_mv as i32 - ir_drop
        }
    } else if chg_done {
        meas_mv as i32
    } else {
        meas_mv as i32 + 55
    };
    ocv_i32.clamp(3000, 4250) as u16
}

/// Decoded hardware battery / power-path charging state.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum PmuChargeState {
    /// Running purely on battery (unplugged).
    Discharging = 0,
    /// Actively charging battery (CC or CV taper; `CHRG#` asserted on external power).
    ChargingCcCv = 1,
    /// Charging terminated at 4.20 V CV (`CHRG#` deasserted while external charge path active & V_bat >= 4.11 V).
    ChargeDone = 2,
    /// External VBUS/DC9V present without active charging (e.g., USB `No-Power` mode or pre-charge idle).
    ExternalIdle = 3,
    /// Reverse OTG 5 V sourcing from internal battery.
    ReverseOtg = 4,
    /// Boot ADC / PMU initial settling window (`1500 ms`, displays `--%`).
    Calibrating = 5,
}

impl PmuChargeState {
    pub const fn from_u8(v: u8) -> Self {
        match v {
            1 => Self::ChargingCcCv,
            2 => Self::ChargeDone,
            3 => Self::ExternalIdle,
            4 => Self::ReverseOtg,
            5 => Self::Calibrating,
            _ => Self::Discharging,
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::Discharging => "Discharging",
            Self::ChargingCcCv => "ChargingCC_CV",
            Self::ChargeDone => "ChargeDone",
            Self::ExternalIdle => "ExternalIdle",
            Self::ReverseOtg => "ReverseOTG",
            Self::Calibrating => "Calibrating",
        }
    }

    /// True ONLY when battery is actively accepting charge current (`+` indicator).
    pub const fn is_actively_charging(self) -> bool {
        matches!(self, Self::ChargingCcCv)
    }
}

/// Real-time trimmed-mean + EMA (`tau = 4 s`) battery fuel gauge with dynamic plug-in IR-offset anchoring.
///
/// Enforces physical Li-ion constraints:
/// - `255` (`Calibrating`) during the initial `1500 ms` boot settling window (never fake `100%`),
/// - Plug-in IR-offset anchoring (`clamp(80..=260 mV)`) so plugging in an 80% pack stays anchored near `80%`,
/// - `99%` hard cap while `ChargingCcCv` (`100%` ONLY on sustained `ChargeDone`),
/// - Upward slew capped at `+1%` per `25 s` while charging; `3 s` unplug settling + smooth downward convergence.
#[derive(Debug, Clone, Copy)]
pub struct BatterySocTracker {
    pub seeded: bool,
    pub boot_wait_ms: u32,
    pub v_filt_mv: f32,
    pub last_ocv_mv: u16,
    pub raw_soc_pct: u8,
    pub display_pct: u8,
    pub last_step_ms: u32,
    chg_pin_debounce: u8,
    chg_pin_seeded: bool,
    pub chg_pin_debounced: bool,
    pub full_latched: bool,
    pub chg_state: PmuChargeState,
    was_ext_pwr: bool,
    was_actively_charging: bool,
    pre_plug_mv: f32,
    chg_ir_offset_mv: f32,
    plug_settle_ms: u32,
    plug_anchor_pct: u8,
    unplug_settle_ms: u32,
    chg_done_hold_ms: u32,
    high_v_hold_ms: u32,
    active_charge_ms: u32,
    clock_hold_ms: u32,
    step_elapsed_ms: u32,
    last_audio_blocks: u32,
    audio_blocks_seeded: bool,
    audio_rem_samples: u32,
    sample_count: u8,
}

impl Default for BatterySocTracker {
    fn default() -> Self {
        Self::new()
    }
}

impl BatterySocTracker {
    pub const fn new() -> Self {
        Self {
            seeded: false,
            boot_wait_ms: 0,
            v_filt_mv: 3840.0,
            last_ocv_mv: 3840,
            raw_soc_pct: 50,
            display_pct: 255,
            last_step_ms: 0,
            chg_pin_debounce: 0,
            chg_pin_seeded: false,
            chg_pin_debounced: false,
            full_latched: false,
            chg_state: PmuChargeState::Calibrating,
            was_ext_pwr: false,
            was_actively_charging: false,
            pre_plug_mv: 3840.0,
            chg_ir_offset_mv: 140.0,
            plug_settle_ms: 0,
            plug_anchor_pct: 255,
            unplug_settle_ms: 0,
            chg_done_hold_ms: 0,
            high_v_hold_ms: 0,
            active_charge_ms: 0,
            clock_hold_ms: 0,
            step_elapsed_ms: 0,
            last_audio_blocks: 0,
            audio_blocks_seeded: false,
            audio_rem_samples: 0,
            sample_count: 0,
        }
    }

    /// Arms a 2.5 s DVFS clock-step sag hold so ARM frequency/voltage changes never perturb SoC%.
    pub fn notify_clock_step(&mut self) {
        self.clock_hold_ms = 2_500;
    }

    /// Computes exact elapsed milliseconds from the 48 kHz audio block counter (`64 / 48000 s` per block),
    /// falling back to `fallback_dt_ms` before audio DMA starts.
    pub fn dt_ms_from_audio_blocks(&mut self, audio_blocks: u32, fallback_dt_ms: u32) -> u32 {
        if !self.audio_blocks_seeded {
            self.audio_blocks_seeded = true;
            self.last_audio_blocks = audio_blocks;
            return fallback_dt_ms.clamp(1, 5_000);
        }
        let d_blk = audio_blocks.wrapping_sub(self.last_audio_blocks);
        self.last_audio_blocks = audio_blocks;
        if d_blk == 0 || d_blk > 4_000 {
            return fallback_dt_ms.clamp(1, 5_000);
        }
        let total_units = d_blk.saturating_mul(64).saturating_add(self.audio_rem_samples);
        let ms = total_units / 48;
        self.audio_rem_samples = total_units % 48;
        ms.max(1).clamp(1, 5_000)
    }

    /// Updates the tracker with the latest measured pack voltage, PMU flags, and debounced `CHRG#` pin.
    #[allow(clippy::too_many_arguments)]
    pub fn update(
        &mut self,
        meas_mv: u16,
        chg_ma: Option<i16>,
        pmu_has_ack: bool,
        vbus: bool,
        dc9v: bool,
        chg_path_en: bool,
        rev_pwr: bool,
        chg_pin_raw: bool,
        dt_ms: u32,
        now_ms: u32,
    ) -> u8 {
        let dt_clamped = dt_ms.clamp(1, 5_000);
        // Debounce open-drain CHRG# pin over 4 ticks so brief switching spikes never flap state.
        if !self.chg_pin_seeded {
            self.chg_pin_seeded = true;
            self.chg_pin_debounced = chg_pin_raw;
            self.chg_pin_debounce = if chg_pin_raw { 6 } else { 0 };
        } else if chg_pin_raw {
            self.chg_pin_debounce = self.chg_pin_debounce.saturating_add(1).min(6);
            if self.chg_pin_debounce >= 4 {
                self.chg_pin_debounced = true;
            }
        } else {
            self.chg_pin_debounce = self.chg_pin_debounce.saturating_sub(1);
            if self.chg_pin_debounce <= 2 {
                self.chg_pin_debounced = false;
            }
        }

        let ext_pwr = (vbus || dc9v) && !rev_pwr;
        let active_chg_pin = ext_pwr && (chg_path_en || !pmu_has_ack) && self.chg_pin_debounced;
        let power_transition = self.seeded && (ext_pwr != self.was_ext_pwr);

        // Track plug-in and unplug transitions AFTER initial calibration.
        if self.seeded {
            if ext_pwr && !self.was_ext_pwr {
                // Anchors IR jump across plug-in without bumping displayed percentage.
                self.plug_settle_ms = 0;
                self.unplug_settle_ms = 0;
                self.active_charge_ms = 0;
                self.plug_anchor_pct = self.display_pct.min(99);
                self.was_actively_charging = active_chg_pin;
                self.chg_done_hold_ms = 0;
                self.high_v_hold_ms = 0;
                self.step_elapsed_ms = 0;
                self.chg_ir_offset_mv = ((meas_mv as f32) - self.pre_plug_mv).clamp(80.0, 260.0);
                self.last_step_ms = now_ms;
            } else if !ext_pwr && self.was_ext_pwr {
                self.full_latched = false;
                self.was_actively_charging = false;
                self.active_charge_ms = 0;
                self.plug_settle_ms = 0;
                self.chg_done_hold_ms = 0;
                self.high_v_hold_ms = 0;
                self.step_elapsed_ms = 0;
                self.unplug_settle_ms = 3_000;
                self.last_step_ms = now_ms;
            }
        }
        self.was_ext_pwr = ext_pwr;

        if !ext_pwr || meas_mv < 4090 {
            self.full_latched = false;
            self.chg_done_hold_ms = 0;
            self.high_v_hold_ms = 0;
            if !ext_pwr {
                self.active_charge_ms = 0;
            }
        } else if !self.full_latched {
            if active_chg_pin {
                self.was_actively_charging = true;
                self.active_charge_ms = self.active_charge_ms.saturating_add(dt_clamped);
                self.chg_done_hold_ms = 0;
                self.high_v_hold_ms = 0;
            } else if self.was_actively_charging {
                if self.v_filt_mv >= 4155.0 || (!self.seeded && meas_mv >= 4155) {
                    self.chg_done_hold_ms = self.chg_done_hold_ms.saturating_add(dt_clamped);
                    if self.chg_done_hold_ms >= 6_000 {
                        self.full_latched = true;
                    }
                } else {
                    self.chg_done_hold_ms = 0;
                }
                if chg_path_en && meas_mv >= 4185 {
                    self.high_v_hold_ms = self.high_v_hold_ms.saturating_add(dt_clamped);
                    if self.high_v_hold_ms >= 180_000 {
                        self.full_latched = true;
                    }
                } else {
                    self.high_v_hold_ms = 0;
                }
            } else if ext_pwr && (self.v_filt_mv >= 4165.0 || (!self.seeded && meas_mv >= 4165)) {
                // Booted while already topped off (`CHRG#` high, terminal voltage at 4.165+ V).
                self.chg_done_hold_ms = self.chg_done_hold_ms.saturating_add(dt_clamped);
                if self.chg_done_hold_ms >= 2_000 {
                    self.full_latched = true;
                }
            } else {
                self.chg_done_hold_ms = 0;
                self.high_v_hold_ms = 0;
            }
        }

        let hold_clock_sag = self.clock_hold_ms > 0 && self.seeded && !power_transition;
        if self.clock_hold_ms > 0 {
            self.clock_hold_ms = self.clock_hold_ms.saturating_sub(dt_clamped);
        }

        // Fast-settle EMA during 1.5 s boot calibration, 3.0 s plug-in IR measurement, & 3.0 s unplug relaxation;
        // steady-state EMA `tau = 4.0 s`.
        let tau_ms = if !self.seeded {
            500.0f32
        } else if (ext_pwr && self.plug_settle_ms < 3_000) || (!ext_pwr && self.unplug_settle_ms > 0) {
            450.0f32
        } else {
            4_000.0f32
        };
        if self.sample_count == 0 {
            self.v_filt_mv = (meas_mv as f32).clamp(3000.0, 4250.0);
            self.sample_count = 1;
        } else if !hold_clock_sag {
            let alpha = (dt_clamped as f32) / (tau_ms + (dt_clamped as f32));
            self.v_filt_mv += alpha * (((meas_mv as f32).clamp(3000.0, 4250.0)) - self.v_filt_mv);
        }

        let in_plug_settle = ext_pwr && self.plug_settle_ms < 3_000 && self.seeded;
        if in_plug_settle {
            self.plug_settle_ms = self.plug_settle_ms.saturating_add(dt_clamped);
            self.chg_ir_offset_mv = (self.v_filt_mv - self.pre_plug_mv).clamp(80.0, 260.0);
        } else if !ext_pwr && !hold_clock_sag {
            self.pre_plug_mv = self.v_filt_mv;
        }

        // Separate VBUS_PRESENT, CHARGING_ACTIVE, and CHARGE_DONE cleanly.
        let candidate_state = if rev_pwr {
            PmuChargeState::ReverseOtg
        } else if self.full_latched && ext_pwr {
            PmuChargeState::ChargeDone
        } else if active_chg_pin {
            PmuChargeState::ChargingCcCv
        } else if ext_pwr {
            PmuChargeState::ExternalIdle
        } else {
            PmuChargeState::Discharging
        };

        let chg_active = candidate_state == PmuChargeState::ChargingCcCv;
        let chg_done = candidate_state == PmuChargeState::ChargeDone;

        let comp_mv = if let Some(i_ma) = chg_ma {
            (self.v_filt_mv - ((i_ma as f32) * (DEFAULT_PACK_R_INT_MOHM as f32)) * 0.001).clamp(3000.0, 4250.0)
        } else if chg_active {
            // Keep anchored IR offset stable through CC; only allow gradual CV taper once sustained in CV >= 120s.
            let taper = if self.active_charge_ms >= 120_000 && self.v_filt_mv >= 4185.0 {
                ((4215.0 - self.v_filt_mv) / 45.0).clamp(0.35, 1.0)
            } else {
                1.0
            };
            (self.v_filt_mv - self.chg_ir_offset_mv * taper).clamp(3000.0, 4200.0)
        } else {
            self.v_filt_mv.clamp(3000.0, 4250.0)
        };
        let comp_mv_u16 = (comp_mv + 0.5) as u16;
        self.last_ocv_mv = comp_mv_u16;
        self.raw_soc_pct = loaded_mv_to_soc_pct(comp_mv_u16);

        // Hold Calibrating (255) for the first 1500 ms so initial ADC & PMU settle before showing %.
        if !self.seeded {
            self.boot_wait_ms = self.boot_wait_ms.saturating_add(dt_clamped);
            if self.boot_wait_ms >= 1_500 && (pmu_has_ack || self.boot_wait_ms >= 1_800) {
                self.seeded = true;
                self.pre_plug_mv = comp_mv;
                self.was_ext_pwr = ext_pwr;
                self.was_actively_charging = active_chg_pin;
                self.chg_state = candidate_state;
                self.display_pct = if chg_active {
                    self.raw_soc_pct.min(99)
                } else if chg_done {
                    100
                } else {
                    self.raw_soc_pct
                };
                self.last_step_ms = now_ms;
                self.step_elapsed_ms = 0;
            } else {
                self.chg_state = PmuChargeState::Calibrating;
                self.display_pct = 255;
            }
            return self.display_pct;
        }

        self.chg_state = candidate_state;
        if hold_clock_sag {
            return self.display_pct;
        }

        let filt_soc = loaded_mv_to_soc_pct(comp_mv_u16);
        self.step_elapsed_ms = self.step_elapsed_ms.saturating_add(dt_clamped);

        match candidate_state {
            PmuChargeState::ChargingCcCv => {
                // Keep display anchored during 3s plug-in IR measurement; hard cap at 99% until ChargeDone;
                // increment at most +1% per 25 s when compensated voltage crosses next % + 6 mV hysteresis.
                if in_plug_settle && self.plug_anchor_pct <= 99 {
                    self.display_pct = self.plug_anchor_pct;
                    self.step_elapsed_ms = 0;
                    self.last_step_ms = now_ms;
                    return self.display_pct;
                }
                self.display_pct = self.display_pct.min(99);
                if self.display_pct < 99 && self.step_elapsed_ms >= 25_000 {
                    let next_pct = self.display_pct + 1;
                    let next_mv = loaded_mv_for_soc_pct(next_pct) as f32;
                    if filt_soc.min(99) >= next_pct && comp_mv >= next_mv + 6.0 {
                        self.display_pct = next_pct;
                        self.step_elapsed_ms = 0;
                        self.last_step_ms = now_ms;
                    }
                }
            }
            PmuChargeState::ChargeDone => {
                self.display_pct = 100;
                self.step_elapsed_ms = 0;
                self.last_step_ms = now_ms;
            }
            PmuChargeState::Discharging | PmuChargeState::ReverseOtg | PmuChargeState::ExternalIdle | PmuChargeState::Calibrating => {
                if self.unplug_settle_ms > 0 {
                    self.unplug_settle_ms = self.unplug_settle_ms.saturating_sub(dt_clamped);
                    self.step_elapsed_ms = 0;
                    return self.display_pct;
                }
                if self.display_pct > filt_soc {
                    let gap = self.display_pct.saturating_sub(filt_soc);
                    let interval_ms = if gap > 2 { 1_000 } else { 8_000 };
                    if self.step_elapsed_ms >= interval_ms {
                        let hyst_mv = (comp_mv - 6.0).clamp(3000.0, 4250.0) as u16;
                        if loaded_mv_to_soc_pct(hyst_mv) < self.display_pct {
                            self.display_pct -= 1;
                            self.step_elapsed_ms = 0;
                            self.last_step_ms = now_ms;
                        }
                    }
                }
            }
        }

        self.display_pct
    }

    #[inline]
    pub fn filt_mv_u16(&self) -> u16 {
        (self.v_filt_mv + 0.5).clamp(3000.0, 4250.0) as u16
    }

    #[inline]
    pub fn is_actively_charging(&self) -> bool {
        self.chg_state.is_actively_charging()
    }
}

/// Computes the Ch641 PMU frame checksum: `0xFF ^ XOR(bytes_from_cmd)`.
#[inline]
pub fn pmu_checksum(bytes_from_cmd: &[u8]) -> u8 {
    let mut x = 0u8;
    for &b in bytes_from_cmd {
        x ^= b;
    }
    0xFF ^ x
}

/// Encodes a Ch641 PMU command request `[csum, cmd, len, 0x1F, payload..]` into `out` (`<= 8` bytes).
#[inline]
pub fn encode_pmu_cmd(cmd: u8, payload: &[u8], out: &mut [u8; 8]) -> usize {
    let plen = payload.len().min(4);
    out[1] = cmd;
    out[2] = plen as u8;
    out[3] = 0x1F;
    out[4..4 + plen].copy_from_slice(&payload[..plen]);
    out[0] = pmu_checksum(&out[1..4 + plen]);
    4 + plen
}

/// Decoded Ch641 PMU response frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PmuFrame {
    pub cmd: u8,
    pub len: u8,
    pub type_byte: u8,
    pub payload: [u8; 16],
}

/// Byte-by-byte slip/frame parser for Ch641 responses on `LPUART5`.
#[derive(Debug, Clone, Copy)]
pub struct PmuRxParser {
    buf: [u8; 20],
    len: usize,
}

impl Default for PmuRxParser {
    fn default() -> Self {
        Self::new()
    }
}

impl PmuRxParser {
    pub const fn new() -> Self {
        Self {
            buf: [0; 20],
            len: 0,
        }
    }

    pub fn reset(&mut self) {
        self.len = 0;
    }

    /// Feeds one byte from `LPUART5` RX; returns `Some(PmuFrame)` as soon as a valid checksummed frame completes.
    pub fn feed_byte(&mut self, b: u8) -> Option<PmuFrame> {
        if self.len < self.buf.len() {
            self.buf[self.len] = b;
            self.len += 1;
        } else {
            let cap = self.buf.len();
            self.buf.copy_within(1..cap, 0);
            self.buf[cap - 1] = b;
        }

        // Check every possible frame start inside `self.buf[..self.len]` so stray boot noise never deadlocks framing.
        let mut start = 0usize;
        while start + 4 <= self.len {
            let cmd_b = self.buf[start + 1];
            let plen = self.buf[start + 2] as usize;
            let type_b = self.buf[start + 3];
            let valid_cmd = matches!(cmd_b & 0x7F, 0x01 | 0x02 | 0x08 | 0x0F);
            let valid_hdr = plen <= 16 && valid_cmd && matches!(type_b, 0x01 | 0x02 | 0x1F);
            if valid_hdr {
                let total = 4 + plen;
                if start + total <= self.len {
                    let expected = pmu_checksum(&self.buf[start + 1..start + total]);
                    if self.buf[start] == expected {
                        let mut payload = [0u8; 16];
                        payload[..plen].copy_from_slice(&self.buf[start + 4..start + total]);
                        let frame = PmuFrame {
                            cmd: cmd_b,
                            len: plen as u8,
                            type_byte: type_b,
                            payload,
                        };
                        let rem = self.len - (start + total);
                        if rem > 0 {
                            self.buf.copy_within(start + total..self.len, 0);
                        }
                        self.len = rem;
                        return Some(frame);
                    }
                } else {
                    // Wait for remaining payload bytes of this candidate header.
                    if start > 0 {
                        let rem = self.len - start;
                        self.buf.copy_within(start..self.len, 0);
                        self.len = rem;
                    }
                    return None;
                }
            }
            start += 1;
        }
        if self.len > 4 {
            let keep = 3;
            let drop_n = self.len - keep;
            self.buf.copy_within(drop_n..self.len, 0);
            self.len = keep;
        }
        None
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct QueuedCmd {
    cmd: u8,
    has_arg: bool,
    arg: u8,
}

impl QueuedCmd {
    const fn empty() -> Self {
        Self {
            cmd: 0,
            has_arg: false,
            arg: 0,
        }
    }
}

/// 1-in-flight ACK-verified Ch641 PMU command queue and periodic status poller.
pub struct PmuQueue {
    queue: [QueuedCmd; 8],
    head: usize,
    tail: usize,
    count: usize,
    in_flight: Option<(QueuedCmd, u32, u8)>,
    rx_parser: PmuRxParser,
    desired_mode: u8,
    applied_mode: Option<u8>,
    mode_acked: bool,
    last_poll_ms: u32,
    last_resync_ms: u32,
    pub charging: bool,
    pub vbus_present: bool,
    pub usb_chg_en: bool,
    pub reverse_pwr: bool,
    pub dc_9v_in: bool,
    pub status_seen: bool,
    pub last_status_byte: u8,
    pub aux_u16: u16,
    pub fw_ver: [u8; 4],
    ver_queried: bool,
    pub last_rx_raw: [u8; 8],
    pub last_rx_len: u8,
    pub tx_count: u16,
    pub ack_count: u16,
    pub nak_count: u16,
}

impl Default for PmuQueue {
    fn default() -> Self {
        Self::new()
    }
}

impl PmuQueue {
    pub const fn new() -> Self {
        Self {
            queue: [QueuedCmd::empty(); 8],
            head: 0,
            tail: 0,
            count: 0,
            in_flight: None,
            rx_parser: PmuRxParser::new(),
            desired_mode: 0,
            applied_mode: None,
            mode_acked: false,
            last_poll_ms: 0,
            last_resync_ms: 0,
            charging: false,
            vbus_present: false,
            usb_chg_en: false,
            reverse_pwr: false,
            dc_9v_in: false,
            status_seen: false,
            last_status_byte: 0,
            aux_u16: 0,
            fw_ver: [0; 4],
            ver_queried: false,
            last_rx_raw: [0; 8],
            last_rx_len: 0,
            tx_count: 0,
            ack_count: 0,
            nak_count: 0,
        }
    }

    fn push_cmd(&mut self, cmd: u8, arg: Option<u8>) {
        if self.count >= self.queue.len() {
            return;
        }
        self.queue[self.tail] = QueuedCmd {
            cmd,
            has_arg: arg.is_some(),
            arg: arg.unwrap_or(0),
        };
        self.tail = (self.tail + 1) & 7;
        self.count += 1;
    }

    fn pop_cmd(&mut self) -> Option<QueuedCmd> {
        if self.count == 0 {
            return None;
        }
        let item = self.queue[self.head];
        self.head = (self.head + 1) & 7;
        self.count -= 1;
        Some(item)
    }

    /// Enqueues the stock GP-150 V1.1.1 Ch641 command sequence for `mode`:
    /// - `0` (Charge):   `(0x81, 0)` then `(0x82, 1)`
    /// - `1` (No Power): `(0x81, 0)` then `(0x82, 0)`
    /// - `2` (Reverse):  `(0x81, 1)`
    pub fn set_usb_mode(&mut self, mode: u8) {
        let m = mode.min(2);
        self.desired_mode = m;
        self.applied_mode = Some(m);
        self.mode_acked = false;
        self.head = 0;
        self.tail = 0;
        self.count = 0;
        self.in_flight = None;

        match m {
            0 => {
                self.push_cmd(0x81, Some(0));
                self.push_cmd(0x82, Some(1));
            }
            1 => {
                self.push_cmd(0x81, Some(0));
                self.push_cmd(0x82, Some(0));
            }
            _ => {
                self.push_cmd(0x81, Some(1));
            }
        }
        self.push_cmd(0x0F, None);
    }

    pub fn desired_mode(&self) -> u8 {
        self.desired_mode
    }

    pub fn is_mode_acked(&self) -> bool {
        self.mode_acked
    }

    /// Processes one received byte from `LPUART5`.
    pub fn feed_rx_byte(&mut self, b: u8) {
        let Some(frame) = self.rx_parser.feed_byte(b) else {
            return;
        };

        // Reconstruct raw wire bytes `[csum, cmd, len, type, p0..p3]` for live PMU diagnostics.
        let plen = (frame.len as usize).min(4);
        let mut raw = [0u8; 8];
        raw[1] = frame.cmd;
        raw[2] = frame.len;
        raw[3] = frame.type_byte;
        let full_plen = (frame.len as usize).min(16);
        let mut xor = frame.cmd ^ frame.len ^ frame.type_byte;
        for i in 0..full_plen {
            xor ^= frame.payload[i];
            if i < plen {
                raw[4 + i] = frame.payload[i];
            }
        }
        raw[0] = 0xFF ^ xor;
        self.last_rx_raw = raw;
        self.last_rx_len = (4 + plen) as u8;

        // CH641 firmware version response (`cmd = 0x08`, stock `0x111d0`).
        if (frame.cmd & 0x7F) == 0x08 && frame.len >= 4 {
            self.fw_ver.copy_from_slice(&frame.payload[0..4]);
        }

        // Status response (`cmd = 0x0F` / `0x8F`) matching stock V1.1.1 (`0x11200..0x1122e`):
        // - `payload[0] & 0x01`: USB VBUS present
        // - `payload[0] & 0x02`: USB charge enabled (remains set even when unplugged in Charge mode!)
        // - `payload[0] & 0x04`: Reverse OTG power output active
        // - `payload[0] & 0x08`: 9V DC adapter barrel power present
        if (frame.cmd & 0x7F) == 0x0F && frame.len >= 1 {
            let p0 = frame.payload[0];
            self.status_seen = true;
            self.last_status_byte = p0;
            self.vbus_present = (p0 & 0x01) != 0;
            self.usb_chg_en = (p0 & 0x02) != 0;
            self.reverse_pwr = (p0 & 0x04) != 0;
            self.dc_9v_in = (p0 & 0x08) != 0;
            if frame.len >= 4 {
                self.aux_u16 = u16::from_le_bytes([frame.payload[2], frame.payload[3]]);
            } else if frame.len >= 2 {
                self.aux_u16 = frame.payload[1] as u16;
            }
            self.charging = self.dc_9v_in
                || (self.vbus_present && self.usb_chg_en && !self.reverse_pwr);
            let mode_matches = match self.desired_mode {
                0 => self.usb_chg_en && !self.reverse_pwr,
                1 => !self.usb_chg_en && !self.reverse_pwr,
                2 => self.reverse_pwr,
                _ => false,
            };
            if mode_matches && self.count == 0 {
                self.mode_acked = true;
            }
        }

        if let Some((sent, _, _)) = self.in_flight {
            let cmd_match = (frame.cmd & 0x7F) == (sent.cmd & 0x7F)
                || frame.type_byte == 0x01
                || frame.type_byte == 0x02;
            if cmd_match {
                if frame.type_byte == 0x02 {
                    self.nak_count = self.nak_count.wrapping_add(1);
                    // Force immediate retransmit on next 10ms tick
                    if let Some((c, _, r)) = self.in_flight {
                        self.in_flight = Some((c, 0, r));
                    }
                } else {
                    self.ack_count = self.ack_count.wrapping_add(1);
                    self.in_flight = None;
                    if sent.cmd == 0x82 || (sent.cmd == 0x81 && self.desired_mode == 2) {
                        self.mode_acked = true;
                    }
                }
            }
        }
    }

    /// Called every 10 ms (`stock 0x1dc40`). Writes up to 1 frame into `out_frame` and returns its byte length (`0` if none).
    pub fn tick_10ms(&mut self, now_ms: u32, out_frame: &mut [u8; 8]) -> usize {
        if let Some((cmd, sent_ms, retries)) = self.in_flight {
            if sent_ms != 0 && now_ms.wrapping_sub(sent_ms) < 600 {
                return 0;
            }
            if retries < 5 {
                let next_r = retries + 1;
                self.in_flight = Some((cmd, now_ms.max(1), next_r));
                self.tx_count = self.tx_count.wrapping_add(1);
                return if cmd.has_arg {
                    encode_pmu_cmd(cmd.cmd, &[cmd.arg], out_frame)
                } else {
                    encode_pmu_cmd(cmd.cmd, &[], out_frame)
                };
            }
            // Exhausted 5 retries without ACK; drop in-flight and schedule periodic re-sync.
            self.in_flight = None;
        }

        if self.applied_mode != Some(self.desired_mode) {
            self.set_usb_mode(self.desired_mode);
        } else if !self.mode_acked
            && self.count == 0
            && now_ms.wrapping_sub(self.last_resync_ms) >= 2000
        {
            self.last_resync_ms = now_ms;
            self.set_usb_mode(self.desired_mode);
        }

        if self.count == 0 && now_ms.wrapping_sub(self.last_poll_ms) >= 500 {
            self.last_poll_ms = now_ms;
            self.push_cmd(0x0F, None);
        } else if !self.ver_queried && self.count == 0 && self.applied_mode.is_some() && self.status_seen {
            self.ver_queried = true;
            self.push_cmd(0x08, None);
        }

        if let Some(next) = self.pop_cmd() {
            self.in_flight = Some((next, now_ms.max(1), 0));
            self.tx_count = self.tx_count.wrapping_add(1);
            return if next.has_arg {
                encode_pmu_cmd(next.cmd, &[next.arg], out_frame)
            } else {
                encode_pmu_cmd(next.cmd, &[], out_frame)
            };
        }

        0
    }
}

/// Thermal + battery gig-safety watchdog for `AUTO` / `TURBO` / `EXTREME (864 MHz)`:
/// - `die_c >= 90°C`: hard emergency cap at `600 MHz`
/// - `die_c >= 85°C` OR unplugged `batt_mv < 3500 mV` (`!= 0`): step down `864 -> 792 MHz` (`TURBO`)
/// - `die_c <= 78°C` AND (`ext_pwr || batt_mv >= 3600`): allow full `864 MHz` headroom again.
#[inline]
pub fn evaluate_thermal_batt_cap(
    cur_cap_mhz: u16,
    die_c: i8,
    ext_pwr: bool,
    batt_mv: u16,
) -> (u16, bool) {
    if die_c >= 90 {
        return (600, cur_cap_mhz > 792);
    }
    let low_batt_unplugged = !ext_pwr && batt_mv > 0 && batt_mv < 3500;
    if die_c >= 85 || low_batt_unplugged {
        let next = cur_cap_mhz.min(792);
        return (next, cur_cap_mhz > 792 && next <= 792);
    }
    if die_c <= 78 && (ext_pwr || batt_mv == 0 || batt_mv >= 3600) {
        return (864, false);
    }
    (cur_cap_mhz.clamp(600, 864), false)
}
