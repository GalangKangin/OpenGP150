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

/// Typical internal resistance of the GP-150 1S 3000 mAh Li-ion pack (milliohms).
pub const DEFAULT_PACK_R_INT_MOHM: i32 = 110;

/// Sentinel for `chg_ma` wire telemetry when hardware has no current-sense readout (CH641 is PD-only).
pub const CHG_MA_UNAVAILABLE: i16 = i16::MIN;

/// Linearly interpolates resting open-circuit voltage `ocv_mv` into `0..=100%` SoC.
pub fn ocv_mv_to_soc_pct(ocv_mv: u16) -> u8 {
    if ocv_mv <= LIION_OCV_LUT[0].0 {
        return 0;
    }
    let last = LIION_OCV_LUT[LIION_OCV_LUT.len() - 1];
    if ocv_mv >= last.0 {
        return 100;
    }
    for w in LIION_OCV_LUT.windows(2) {
        let (v0, p0) = w[0];
        let (v1, p1) = w[1];
        if ocv_mv >= v0 && ocv_mv <= v1 {
            let dv = (v1 - v0) as u32;
            let dp = (p1 - p0) as u32;
            let frac = ((ocv_mv - v0) as u32 * dp + dv / 2) / dv;
            return p0 + frac as u8;
        }
    }
    100
}

/// Inverse lookup: returns the resting `V_ocv` (mV) corresponding to `soc_pct` (`0..=100`).
pub fn ocv_mv_for_soc_pct(soc_pct: u8) -> u16 {
    if soc_pct == 0 {
        return LIION_OCV_LUT[0].0;
    }
    if soc_pct >= 100 {
        return LIION_OCV_LUT[LIION_OCV_LUT.len() - 1].0;
    }
    for w in LIION_OCV_LUT.windows(2) {
        let (v0, p0) = w[0];
        let (v1, p1) = w[1];
        if soc_pct >= p0 && soc_pct <= p1 {
            let dp = (p1 - p0) as u32;
            let dv = (v1 - v0) as u32;
            let off = ((soc_pct - p0) as u32 * dv + dp / 2) / dp;
            return v0 + off as u16;
        }
    }
    LIION_OCV_LUT[LIION_OCV_LUT.len() - 1].0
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
}

impl PmuChargeState {
    pub const fn from_u8(v: u8) -> Self {
        match v {
            1 => Self::ChargingCcCv,
            2 => Self::ChargeDone,
            3 => Self::ExternalIdle,
            4 => Self::ReverseOtg,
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
        }
    }

    /// True ONLY when battery is actively accepting charge current (`+` indicator).
    pub const fn is_actively_charging(self) -> bool {
        matches!(self, Self::ChargingCcCv)
    }
}

/// Real-time IR-compensated, EMA-filtered (`tau = 20 s`), monotonic battery SoC estimator.
///
/// Enforces physical Li-ion constraints:
/// - `99%` CV cap while `ChargingCcCv` (`100%` only on `ChargeDone`),
/// - Never rises while discharging; never drops while charging,
/// - At most `+1%` per `30 s` while charging AND strictly gated on filtered `V_ocv` crossing the next `%` threshold.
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
            display_pct: 100,
            last_step_ms: 0,
            chg_pin_debounce: 0,
            chg_pin_seeded: false,
            chg_pin_debounced: false,
            full_latched: false,
            chg_state: PmuChargeState::Discharging,
        }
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

        // Latch ChargeDone once full termination is confirmed so periodic V_rechg maintenance top-off
        // pulses (~4.12 V) do not flap between 100% and 100%+ while plugged into external power.
        if !chg_path_en || rev_pwr || (!vbus && !dc9v) || meas_mv < 4050 {
            self.full_latched = false;
        } else if !self.chg_pin_debounced && meas_mv >= 4110 {
            self.full_latched = true;
        }

        // Separate VBUS_PRESENT, CHARGING_ACTIVE, and CHARGE_DONE cleanly.
        let chg_state = if rev_pwr {
            PmuChargeState::ReverseOtg
        } else if self.full_latched {
            PmuChargeState::ChargeDone
        } else if chg_path_en && self.chg_pin_debounced {
            PmuChargeState::ChargingCcCv
        } else if chg_path_en && !self.chg_pin_debounced && meas_mv >= 4110 {
            PmuChargeState::ChargeDone
        } else if vbus || dc9v {
            PmuChargeState::ExternalIdle
        } else {
            PmuChargeState::Discharging
        };
        self.chg_state = chg_state;

        let chg_active = chg_state == PmuChargeState::ChargingCcCv;
        let chg_done = chg_state == PmuChargeState::ChargeDone;
        // In USB No-Power mode (VBUS present, charge path disabled, no 9V DC), the battery still supplies load (+55 mV).
        let ext_no_load = chg_state == PmuChargeState::ExternalIdle && (chg_path_en || dc9v);
        let ocv_mv = if ext_no_load && chg_ma.is_none() {
            meas_mv.clamp(3000, 4250)
        } else {
            compensate_ocv_mv(meas_mv, chg_ma, chg_active, chg_done, DEFAULT_PACK_R_INT_MOHM)
        };
        self.last_ocv_mv = ocv_mv;
        self.raw_soc_pct = ocv_mv_to_soc_pct(ocv_mv);

        // Wait up to 450 ms at boot for the first CH641 0x0F ACK before latching initial display_pct.
        if !self.seeded {
            self.boot_wait_ms = self.boot_wait_ms.saturating_add(dt_ms);
            self.v_filt_mv = ocv_mv as f32;
            let initial_pct = if chg_active {
                self.raw_soc_pct.min(99)
            } else if chg_done {
                100
            } else {
                self.raw_soc_pct
            };
            self.display_pct = initial_pct;
            if pmu_has_ack || self.boot_wait_ms >= 450 {
                self.seeded = true;
                self.last_step_ms = now_ms;
            }
            return self.display_pct;
        }

        // First-order EMA on IR-compensated OCV (`tau = 20 s`).
        let dt_f = (dt_ms.clamp(1, 5_000)) as f32;
        let alpha = dt_f / (20_000.0 + dt_f);
        self.v_filt_mv += alpha * ((ocv_mv as f32) - self.v_filt_mv);
        let filt_mv_u16 = (self.v_filt_mv + 0.5).clamp(3000.0, 4250.0) as u16;
        let filt_soc = ocv_mv_to_soc_pct(filt_mv_u16);

        match chg_state {
            PmuChargeState::ChargingCcCv => {
                // Never drop while actively charging; cap at 99% until hardware asserts CHARGE_DONE;
                // increment at most +1% per 30 s AND only when filtered V_ocv genuinely crosses the next % threshold + 6 mV hysteresis.
                self.display_pct = self.display_pct.min(99);
                if self.display_pct < 99 && now_ms.wrapping_sub(self.last_step_ms) >= 30_000 {
                    let next_pct = self.display_pct + 1;
                    let next_mv = ocv_mv_for_soc_pct(next_pct) as f32;
                    if filt_soc.min(99) >= next_pct && self.v_filt_mv >= next_mv + 6.0 {
                        self.display_pct = next_pct;
                        self.last_step_ms = now_ms;
                    }
                }
            }
            PmuChargeState::ChargeDone => {
                // Charger IC terminated at 4.20 V CV (debounced CHRG# deasserted + V_bat >= 4.11 V) -> pack is full (100%).
                self.display_pct = 100;
                self.last_step_ms = now_ms;
            }
            PmuChargeState::Discharging | PmuChargeState::ReverseOtg | PmuChargeState::ExternalIdle => {
                // Never rise while discharging/idle; decrement at most -1% per 15 s when filtered OCV drops 10 mV below threshold.
                if self.display_pct > 0 && now_ms.wrapping_sub(self.last_step_ms) >= 15_000 {
                    let hyst_mv = (self.v_filt_mv - 10.0).clamp(3000.0, 4250.0) as u16;
                    if ocv_mv_to_soc_pct(hyst_mv) < self.display_pct {
                        self.display_pct -= 1;
                        self.last_step_ms = now_ms;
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
