// SPDX-License-Identifier: GPL-3.0-only
// OpenGP150-FW — Clean-room ADC1+ADC_ETC (expression/pots), 74HC165/74HC595 panel shift-register,
// LED matrix, and LPUART1 (31,250 MIDI) / LPUART5 (115,200) drivers.
// Derived from FUN_00003758, FUN_00003594, FUN_000036ca, FUN_00003608, FUN_00022518, FUN_0000cbb0, FUN_00025f48.

use core::cell::UnsafeCell;
use core::sync::atomic::{AtomicBool, AtomicU8, Ordering};

use crate::hal::{mmio_modify32, mmio_read32, mmio_write32, nvic_enable_irq, spin_wait_mask32};
use crate::iomuxc::{gpio_read_pin, gpio_write_pin, GPIO1_BASE, GPIO2_BASE, GPIO3_BASE};

pub const ADC1_BASE: usize = 0x400C_4000;
pub const ADC_ETC_BASE: usize = 0x403B_0000;
pub const LPUART1_BASE: usize = 0x4018_4000;
pub const LPUART5_BASE: usize = 0x4019_4000;

// ADC1 offsets
const ADC_HC0: usize = ADC1_BASE + 0x00;
const ADC_HC1: usize = ADC1_BASE + 0x04;
const ADC_CFG: usize = ADC1_BASE + 0x44;
const ADC_GC: usize = ADC1_BASE + 0x48;
const ADC_GS: usize = ADC1_BASE + 0x4C;

// ADC_ETC offsets
const ADC_ETC_CTRL: usize = ADC_ETC_BASE + 0x00;
const ADC_ETC_TRIG0_BASE: usize = ADC_ETC_BASE + 0x10;
const ADC_ETC_TRIG_STRIDE: usize = 0x28;

// 8-channel ADC1 scan order (`FUN_00003758`)
const ADC_ETC_TRIG0_CHANNELS: [u32; 8] = [12, 10, 8, 9, 13, 15, 14, 11];

// Shift-register & discrete control GPIO pins (`FUN_000053bc`, `FUN_00022518`, `FUN_0000cbb0`)
const SR_SCK_PIN: u8 = 11;    // GPIO2[11]
const SR_LATCH_PIN: u8 = 14;  // GPIO2[14]
const SR_LOAD_PIN: u8 = 21;   // GPIO2[21] (active low parallel load)
const SR_MISO_PIN: u8 = 24;   // GPIO2[24]
const SR_MOSI_PIN: u8 = 25;   // GPIO2[25]
const PANEL_LED_PIN: u8 = 15; // GPIO2[15]

/// Initializes `ADC1` (`0x400C_4000`) & `ADC_ETC` (`0x403B_0000`) for PIT0-triggered multi-channel scans (`FUN_00003758`).
pub unsafe fn init_adc_and_etc() -> bool {
    unsafe {
        mmio_write32(ADC_CFG, 0xE338);
        mmio_write32(ADC_GC, 0x21);
        mmio_write32(ADC_HC0, 0x10);
        mmio_write32(ADC_HC1, 0x10);

        // Perform ADC1 self-calibration (`FUN_00002de8`)
        mmio_modify32(ADC_GC, |gc| gc | (1 << 7)); // CAL = 1
        let cal_ok = spin_wait_mask32(ADC_GC, 1 << 7, false, 200_000);
        let cal_err = (mmio_read32(ADC_GS) & (1 << 1)) != 0; // CALF

        // Reset & configure ADC_ETC CTRL: enable Trig0 | Trig1, software poll mode (`FUN_00003594`)
        mmio_write32(ADC_ETC_CTRL, 1 << 31); // SOFTRST
        mmio_write32(ADC_ETC_CTRL, 0);
        mmio_write32(ADC_ETC_CTRL, 0x0000_0003); // PRE_DIVIDER=0, DMA_MODE_SEL=0, TRIG_ENABLE = bits 0..1

        // Trig 0: 8-channel hardware chain (length = 7 = `8 - 1` at `[11:8]` in CTRL)
        let trig0 = ADC_ETC_TRIG0_BASE;
        mmio_write32(trig0 + 0x00, 7 << 8); // TRIG0_CTRL: length = 8, HW trigger
        mmio_write32(trig0 + 0x04, 0);      // TRIG0_COUNTER
        for (i, &ch) in ADC_ETC_TRIG0_CHANNELS.iter().enumerate() {
            // Stock FUN_00003758: B2B=1 (bit 12), HWTS=1 (bits 11:4 -> ADC1_HC0), CSEL=ch
            let entry = (1u32 << 12) | (1u32 << 4) | (ch & 0xF);
            let reg = trig0 + 0x08 + (i >> 1) * 4;
            if (i & 1) == 0 {
                mmio_modify32(reg, |v| (v & 0xFFFF_0000) | entry);
            } else {
                mmio_modify32(reg, |v| (v & 0x0000_FFFF) | (entry << 16));
            }
        }

        // Trig 1: 1-channel expression/AUX scan (`ADC2 ch 0`)
        let trig1 = ADC_ETC_TRIG0_BASE + ADC_ETC_TRIG_STRIDE;
        mmio_write32(trig1 + 0x00, 0);
        mmio_write32(trig1 + 0x04, 0);
        // Stock FUN_00003758: B2B=1 (bit 12), HWTS=2 (bits 11:4), CSEL=0
        mmio_write32(trig1 + 0x08, (1u32 << 12) | (2u32 << 4));

        cal_ok && !cal_err
    }
}

/// Reads latest 12-bit conversion values from `ADC_ETC` Trig 0 (`[0..8]`) & Trig 1 (`[8]`).
pub unsafe fn read_adc_etc_channels() -> [u16; 9] {
    let mut out = [0u16; 9];
    for pair in 0..4usize {
        let w = unsafe { mmio_read32(ADC_ETC_TRIG0_BASE + 0x18 + pair * 4) };
        out[pair * 2] = (w & 0x0FFF) as u16;
        out[pair * 2 + 1] = ((w >> 16) & 0x0FFF) as u16;
    }
    let trig1_res = unsafe { mmio_read32(ADC_ETC_TRIG0_BASE + ADC_ETC_TRIG_STRIDE + 0x18) };
    out[8] = (trig1_res & 0x0FFF) as u16;
    out
}

/// Bit-bang full-duplex shift-register exchange for switches, encoders & LEDs (`FUN_00022518`).
#[unsafe(link_section = ".text.itcm")]
pub unsafe fn shift_reg_exchange(tx: &[u8], rx: &mut [u8]) {
    let len = tx.len().min(rx.len());
    unsafe {
        // Active-low parallel load pulse on 74HC165 (`GPIO2[21]`)
        gpio_write_pin(GPIO2_BASE, SR_LOAD_PIN, false);
        gpio_write_pin(GPIO2_BASE, SR_LOAD_PIN, false);
        gpio_write_pin(GPIO2_BASE, SR_LOAD_PIN, true);

        for i in 0..len {
            let out_byte = tx[i];
            let mut in_byte = 0u8;
            for bit in (0..8).rev() {
                gpio_write_pin(GPIO2_BASE, SR_MOSI_PIN, ((out_byte >> bit) & 1) != 0);
                if gpio_read_pin(GPIO2_BASE, SR_MISO_PIN) {
                    in_byte |= 1 << bit;
                }
                gpio_write_pin(GPIO2_BASE, SR_SCK_PIN, true);
                gpio_write_pin(GPIO2_BASE, SR_SCK_PIN, true);
                gpio_write_pin(GPIO2_BASE, SR_SCK_PIN, false);
            }
            rx[i] = in_byte;
        }

        // Latch output registers on 74HC595 (`GPIO2[14]`)
        gpio_write_pin(GPIO2_BASE, SR_LATCH_PIN, true);
        gpio_write_pin(GPIO2_BASE, SR_LATCH_PIN, true);
        gpio_write_pin(GPIO2_BASE, SR_LATCH_PIN, false);
    }
}

/// Sets or clears discrete panel LED on `GPIO2[15]`.
#[inline]
pub unsafe fn set_panel_led(on: bool) {
    unsafe { gpio_write_pin(GPIO2_BASE, PANEL_LED_PIN, on) };
}

// Verified 74HC165 shift-register (`bits 0..5`) + discrete GPIO (`bits 8..12`) active-high pressed masks
pub const SW_DRUM: u16 = 1 << 0;      // 74HC165 bit 0
pub const SW_BT: u16 = 1 << 1;        // 74HC165 bit 1
pub const SW_GLOBAL: u16 = 1 << 2;    // 74HC165 bit 2
pub const SW_SAVE: u16 = 1 << 3;      // 74HC165 bit 3
pub const SW_EDIT: u16 = 1 << 4;      // 74HC165 bit 4
pub const SW_BACK: u16 = 1 << 5;      // 74HC165 bit 5
pub const SW_EXT_FS1: u16 = 1 << 8;   // GPIO1[19]
pub const SW_EXT_FS2: u16 = 1 << 9;   // GPIO1[20]
pub const SW_FS_A: u16 = 1 << 10;     // GPIO3[2] Left Footswitch A
pub const SW_FS_B: u16 = 1 << 11;     // GPIO3[3] Right Footswitch B
pub const SW_PARA_PUSH: u16 = 1 << 12;// GPIO2[26] PARA rotary push

// 74HC595 active-high bitmask constants (inverted at `shift_reg_exchange`).
// Verified against stock GP-150 V1.1.1 ITCM `0x0000cde8` + RGB bit table at `0x00033658`:
//   LED 3 (FS A): R=bit 0, G=bit 1, B=bit 2
//   LED 4 (FS B): R=bit 3, G=bit 4, B=bit 5
pub const LED_FS_A_R: u8 = 1 << 0;
pub const LED_FS_A_G: u8 = 1 << 1;
pub const LED_FS_A_B: u8 = 1 << 2;
pub const LED_FS_B_R: u8 = 1 << 3;
pub const LED_FS_B_G: u8 = 1 << 4;
pub const LED_FS_B_B: u8 = 1 << 5;

/// Encodes active-high 74HC595 RGB bits for footswitch `fs_idx` (`0 = FS A`, `1 = FS B`)
/// and `color_id` (`0=Off, 1=Red, 2=Green, 3=Amber, 4=Blue, 5=Magenta, 6=Cyan, 7=White`).
#[inline]
pub const fn encode_fs_led_bits(fs_idx: u8, color_id: u8) -> u8 {
    let (r, g, b) = if fs_idx == 0 {
        (LED_FS_A_R, LED_FS_A_G, LED_FS_A_B)
    } else {
        (LED_FS_B_R, LED_FS_B_G, LED_FS_B_B)
    };
    match color_id {
        1 => r,         // Red
        2 => g,         // Green
        3 => r | g,     // Amber (R+G)
        4 => b,         // Blue
        5 => r | b,     // Magenta (R+B)
        6 => g | b,     // Cyan (G+B)
        7 => r | g | b, // White (R+G+B: FS A = 0x07, FS B = 0x38)
        _ => 0,         // Off
    }
}

/// Hardware rotary quadrature encoder bases (`ENC1`..`ENC4` = PARA, Quick Knob 1..3).
const ENC_BASES: [usize; 4] = [0x403C_8000, 0x403C_C000, 0x403D_0000, 0x403D_4000];
const CCM_CCGR2: usize = 0x400F_C070;
const CCM_CCGR4: usize = 0x400F_C078;

#[inline]
unsafe fn mmio_read16(addr: usize) -> u16 {
    unsafe { core::ptr::read_volatile(addr as *const u16) }
}

#[inline]
unsafe fn mmio_write16(addr: usize, val: u16) {
    unsafe { core::ptr::write_volatile(addr as *mut u16, val) }
}

/// Initializes i.MX RT106x `ENC1..ENC4` hardware quadrature decoders (stock divisor 4, `FUN_0000d8b0`).
pub unsafe fn init_encoders() {
    unsafe {
        // Ensure XBARA1 (CCGR2 CG11) and ENC1..ENC4 (CCGR4 CG12..15 = bits 24..31) clocks are enabled
        mmio_modify32(CCM_CCGR2, |v| v | (0b11 << 22));
        mmio_modify32(CCM_CCGR4, |v| v | 0xFF00_0000);

        for &base in &ENC_BASES {
            let ctrl_addr = base + 0x00;
            let ctrl = mmio_read16(ctrl_addr) & 0x4889; // clear W1C IRQ flags & mode bits (FUN_0000d69c)
            mmio_write16(ctrl_addr, ctrl);
            mmio_write16(base + 0x02, (4 << 8) | 64); // FILT: FILT_CNT=4 (7 samples), FILT_PER=64 (~2.8-3.4us debounce)
            let ctrl2 = mmio_read16(base + 0x1E) & 0xF458; // CTRL2: reset mod/rev/out modes
            mmio_write16(base + 0x1E, ctrl2);
            mmio_write16(base + 0x24, 0xFFFF); // UCOMP = 0xFFFF
            mmio_write16(base + 0x26, 0xFFFF); // LCOMP = 0xFFFF
            mmio_write16(base + 0x16, 0); // UINIT = 0 (note: +0x1A is read-only IMR!)
            mmio_write16(base + 0x18, 0); // LINIT = 0
            // SWIP software position counter init preserving control bits & clearing W1C flags (FUN_0000d680)
            let swip = (mmio_read16(ctrl_addr) & 0x7EED) | 0x0800;
            mmio_write16(ctrl_addr, swip);
            let _ = mmio_read16(base + 0x0E); // UPOS latches POS->POSDH & LPOSH (FUN_0000d692)
            let _ = mmio_read16(base + 0x14); // LPOSH
            let _ = mmio_read16(base + 0x08); // clear POSDH
        }
    }
}

/// Samples all 4 encoders (`[PARA, Knob1, Knob2, Knob3]`), returning debounced detent-divided deltas (`div = 4`).
pub unsafe fn read_encoder_deltas(filters: &mut [opengp150_core::EncoderFilter; 4]) -> [i8; 4] {
    let mut out = [0i8; 4];
    unsafe {
        for (i, &base) in ENC_BASES.iter().enumerate() {
            let _ = mmio_read16(base + 0x0E); // UPOSH
            let _ = mmio_read16(base + 0x14); // LPOSH
            let delta = mmio_read16(base + 0x08) as i16; // POSDH signed quadrature delta
            out[i] = filters[i].step(delta);
        }
    }
    out
}

// LPUART register offsets (`0x4018_4000` / `0x4019_4000`, `FUN_00025f48`)
const LPUART_GLOBAL: usize = 0x08;
const LPUART_BAUD: usize = 0x10;
const LPUART_STAT: usize = 0x14;
const LPUART_CTRL: usize = 0x18;
const LPUART_DATA: usize = 0x1C;
const LPUART_FIFO: usize = 0x28;
const LPUART_WATER: usize = 0x2C;

/// Computes the active LPUART root clock frequency from `CCM_CSCDR1` (`0x400F_C024`).
///
/// Both stock V1.1.1 (`0x1dd34..0x1dd78`) and `clocks.rs` select `UART_CLK_SEL = 0` (`PLL3_80M = 80 MHz`)
/// with `UART_CLK_PODF = 0` (`/1`), yielding `80_000_000` Hz (or `24_000_000 / podf` if `UART_CLK_SEL = 1`).
#[inline]
unsafe fn lpuart_clock_hz() -> u32 {
    const CCM_CSCDR1: usize = 0x400F_C024;
    let cscdr1 = unsafe { mmio_read32(CCM_CSCDR1) };
    let src_hz = if (cscdr1 & (1 << 6)) != 0 {
        24_000_000
    } else {
        80_000_000
    };
    let podf = (cscdr1 & 0x3F) + 1;
    src_hz / podf
}

/// Initializes an LPUART (`base`, `irq_num`, `baud_hz`, `src_clk_hz`) using the exact `FUN_00025f48` OSR/SBR solver.
pub unsafe fn lpuart_init(base: usize, irq: u8, baud_hz: u32, src_clk_hz: u32) -> bool {
    if baud_hz == 0 {
        return false;
    }

    let mut best_osr = 0u32;
    let mut best_sbr = 0u32;
    let mut best_diff = baud_hz;

    for osr in 4..=32u32 {
        let mut sbr = ((src_clk_hz * 10) / (baud_hz * osr) + 5) / 10;
        if sbr == 0 {
            sbr = 1;
        }
        let actual = src_clk_hz / (osr * sbr);
        let diff = actual.abs_diff(baud_hz);
        if diff <= best_diff {
            best_diff = diff;
            best_osr = osr;
            best_sbr = sbr;
        }
    }

    // Reject if baud error >= 3% (`FUN_00025f48`)
    if best_diff >= (baud_hz * 3) / 100 || best_sbr > 0x1FFF {
        return false;
    }

    unsafe {
        mmio_modify32(base + LPUART_GLOBAL, |g| g | 2); // RST = 1
        mmio_modify32(base + LPUART_GLOBAL, |g| g & !2);

        let mut baud_reg = ((best_osr - 1) << 24) | (best_sbr & 0x1FFF);
        if (4..8).contains(&best_osr) {
            baud_reg |= 1 << 17; // BOTHEDGE
        }
        mmio_write32(base + LPUART_BAUD, baud_reg);
        mmio_write32(base + LPUART_WATER, 0);
        mmio_write32(base + LPUART_FIFO, 0xC088);
        mmio_write32(base + LPUART_CTRL, (0x3 << 18) | (1 << 21)); // TE | RE | RIE
        // Drain 4-byte RX FIFO above DMA10 audio IRQ (2,0) so 115.2 kbps CH641 ACKs & TRS MIDI never overrun.
        nvic_enable_irq(irq, 1, 0);
    }
    true
}

/// Initializes LPUART1 (`0x4018_4000`) at 31,250 bps (MIDI) and LPUART5 (`0x4019_4000`) at 115,200 bps (`FUN_00025f48`).
pub unsafe fn init_uarts() -> (bool, bool) {
    unsafe {
        let clk_hz = lpuart_clock_hz();
        let u1 = lpuart_init(LPUART1_BASE, 20, 31_250, clk_hz);
        let u5 = lpuart_init(LPUART5_BASE, 24, 115_200, clk_hz);
        if u5 {
            PMU_UART_READY.store(true, Ordering::Release);
        }
        (u1, u5)
    }
}

static PMU_UART_READY: AtomicBool = AtomicBool::new(false);
static LAST_USB_CHARGE_MODE: AtomicU8 = AtomicU8::new(0xFF);
static PMU_QUEUE: SyncCell<opengp150_core::pmu::PmuQueue> =
    SyncCell(UnsafeCell::new(opengp150_core::pmu::PmuQueue::new()));

unsafe fn write_lpuart5_bytes(bytes: &[u8]) {
    for &b in bytes {
        for _ in 0..100_000 {
            if unsafe { lpuart_try_write(LPUART5_BASE, b) } {
                break;
            }
            core::hint::spin_loop();
        }
    }
    for _ in 0..100_000 {
        if unsafe { (mmio_read32(LPUART5_BASE + LPUART_STAT) & (1 << 22)) != 0 } {
            break;
        }
        core::hint::spin_loop();
    }
}

/// 16-sample ring buffer trimmed-mean filter (drops 2 lowest + 2 highest outliers, averages middle 12)
/// so switching charger/ADC glitches cannot spike battery voltage or SoC readings.
#[derive(Clone, Copy)]
pub struct BatAdcTrimFilter {
    buf: [u16; 16],
    idx: u8,
    len: u8,
}

impl BatAdcTrimFilter {
    pub const fn new(init: u16) -> Self {
        Self {
            buf: [init; 16],
            idx: 1,
            len: 1,
        }
    }

    pub fn push(&mut self, sample: u16) -> u16 {
        let clamped = sample.min(4095);
        let pos = (self.idx as usize) & 15;
        self.buf[pos] = clamped;
        self.idx = ((pos + 1) & 15) as u8;
        if self.len < 16 {
            self.len += 1;
        }
        let n = self.len as usize;
        let mut sorted = [0u16; 16];
        sorted[..n].copy_from_slice(&self.buf[..n]);
        for i in 1..n {
            let key = sorted[i];
            let mut j = i;
            while j > 0 && sorted[j - 1] > key {
                sorted[j] = sorted[j - 1];
                j -= 1;
            }
            sorted[j] = key;
        }
        let trim = if n >= 16 { 2 } else { 0 };
        let mut sum: u32 = 0;
        let mut cnt: u32 = 0;
        for &v in &sorted[trim..n - trim] {
            sum += v as u32;
            cnt += 1;
        }
        ((sum + cnt / 2) / cnt.max(1)) as u16
    }

    /// Reads 16 fresh PIT-paced (`~1 ms`) battery ADC samples into the trimmed-mean buffer and returns the mean of the middle 12.
    pub unsafe fn prime_burst(&mut self, tick_ms: &core::sync::atomic::AtomicU32) -> u16 {
        let mut out = self.buf[0];
        let mut last_tick = tick_ms.load(Ordering::Relaxed);
        for _ in 0..16 {
            for _ in 0..80_000u32 {
                let cur = tick_ms.load(Ordering::Relaxed);
                if cur != last_tick {
                    last_tick = cur;
                    break;
                }
                core::hint::spin_loop();
            }
            let adc = unsafe { read_adc_etc_channels() };
            out = self.push(adc[6]);
        }
        out
    }
}

/// Converts 12-bit `ADC_ETC` channel 6 (`ADC1 ch 14`) sample + charging state into battery voltage in millivolts.
#[inline]
pub fn battery_mv_from_adc(adc_raw_ch6: u16) -> u16 {
    let v_adc = (adc_raw_ch6 as f32) * (3.3_f32 / 4095.0_f32);
    let mv = v_adc * 1.96_f32 * 1000.0_f32 + 0.5_f32;
    mv.clamp(0.0, 6000.0) as u16
}

/// Converts 12-bit `ADC_ETC` channel 6 (`ADC1 ch 14`) sample + charging state into battery percentage (`0..=100`)
/// using the IR-compensated 21-point 1S Li-ion OCV lookup table (`pmu::LIION_OCV_LUT`).
#[allow(dead_code)]
pub fn compute_battery_pct(adc_raw_ch6: u16, chg_active: bool, chg_done: bool) -> u8 {
    let meas_mv = battery_mv_from_adc(adc_raw_ch6);
    let ocv_mv = opengp150_core::pmu::compensate_ocv_mv(
        meas_mv,
        None,
        chg_active,
        chg_done,
        opengp150_core::pmu::DEFAULT_PACK_R_INT_MOHM,
    );
    let pct = opengp150_core::pmu::ocv_mv_to_soc_pct(ocv_mv);
    if chg_active && !chg_done {
        pct.min(99)
    } else if chg_done {
        100
    } else {
        pct
    }
}

/// Reads the hardware battery charger IC status pin (`GPIO1[11]`, active-HIGH charging / LOW done per stock `0xcb48` & `0x2ff1c`).
#[inline]
pub unsafe fn read_charger_ic_active() -> bool {
    unsafe { gpio_read_pin(GPIO1_BASE, 11) }
}

/// Returns `true` once at least one valid Ch641 PMU `0x0F` status frame has been decoded.
#[inline]
pub fn pmu_status_seen() -> bool {
    let pmu = unsafe { &*PMU_QUEUE.0.get() };
    pmu.status_seen
}

/// Enqueues the GP-150 USB charge mode (`0=Charge`, `1=No Power`, `2=Reverse`) into the ACK-verified Ch641 PMU queue.
pub unsafe fn set_usb_charge_mode(mode: u8) {
    let clamped = mode.min(2);
    if LAST_USB_CHARGE_MODE.swap(clamped, Ordering::AcqRel) == clamped {
        return;
    }
    let pmu = unsafe { &mut *PMU_QUEUE.0.get() };
    pmu.set_usb_mode(clamped);
}

/// Services the 10 ms ACK-verified Ch641 PMU command queue (`stock 0x1dc40`) and returns current `charging` status.
pub unsafe fn pmu_service_10ms(now_ms: u32) -> bool {
    let pmu = unsafe { &mut *PMU_QUEUE.0.get() };
    while let Some(b) = UART5_RX_RING.pop() {
        pmu.feed_rx_byte(b);
    }
    if PMU_UART_READY.load(Ordering::Acquire) {
        let mut frame = [0u8; 8];
        let len = pmu.tick_10ms(now_ms, &mut frame);
        if len > 0 {
            unsafe { write_lpuart5_bytes(&frame[..len]) };
        }
    }
    pmu.charging
}

/// Returns `(tx_count, ack_count, last_status_byte, mode_acked)` for live hardware diagnostics.
#[allow(dead_code)]
pub fn pmu_diag_counts() -> (u16, u16, u8, bool) {
    let pmu = unsafe { &*PMU_QUEUE.0.get() };
    (
        pmu.tx_count,
        pmu.ack_count,
        pmu.last_status_byte,
        pmu.is_mode_acked(),
    )
}

/// Extended Ch641 PMU telemetry snapshot for `--audio-diag`.
pub struct PmuHwDiag {
    pub raw_rx: [u8; 8],
    pub raw_len: u8,
    pub status: u8,
    pub flags: u8,
    pub aux_u16: u16,
    pub tx_count: u16,
    pub ack_count: u16,
}

/// Captures raw last PMU RX frame bytes and decoded flags
/// (`bit0=vbus, bit1=usb_chg, bit2=rev, bit3=dc9v, bit4=chg, bit5=mode_ok, bit6=chg_pin`).
pub fn pmu_ext_diag() -> PmuHwDiag {
    let pmu = unsafe { &*PMU_QUEUE.0.get() };
    let chg_pin = unsafe { read_charger_ic_active() };
    let flags = u8::from(pmu.vbus_present)
        | (u8::from(pmu.usb_chg_en) << 1)
        | (u8::from(pmu.reverse_pwr) << 2)
        | (u8::from(pmu.dc_9v_in) << 3)
        | (u8::from(pmu.charging) << 4)
        | (u8::from(pmu.is_mode_acked()) << 5)
        | (u8::from(chg_pin) << 6);
    PmuHwDiag {
        raw_rx: pmu.last_rx_raw,
        raw_len: pmu.last_rx_len,
        status: pmu.last_status_byte,
        flags,
        aux_u16: pmu.aux_u16,
        tx_count: pmu.tx_count,
        ack_count: pmu.ack_count,
    }
}

#[inline]
pub unsafe fn lpuart_try_write(base: usize, byte: u8) -> bool {
    if unsafe { (mmio_read32(base + LPUART_STAT) & (1 << 23)) != 0 } {
        unsafe { mmio_write32(base + LPUART_DATA, byte as u32) };
        true
    } else {
        false
    }
}

struct SyncCell<T>(UnsafeCell<T>);
unsafe impl<T> Sync for SyncCell<T> {}

const UART_RING_LEN: usize = 64;

struct UartRxRing {
    buf: SyncCell<[u8; UART_RING_LEN]>,
    head: AtomicU8,
    tail: AtomicU8,
}

impl UartRxRing {
    const fn new() -> Self {
        Self {
            buf: SyncCell(UnsafeCell::new([0u8; UART_RING_LEN])),
            head: AtomicU8::new(0),
            tail: AtomicU8::new(0),
        }
    }

    unsafe fn push(&self, b: u8) {
        let head = self.head.load(Ordering::Relaxed) as usize;
        let tail = self.tail.load(Ordering::Acquire) as usize;
        let next = (head + 1) % UART_RING_LEN;
        if next != tail {
            unsafe { (*self.buf.0.get())[head] = b };
            self.head.store(next as u8, Ordering::Release);
        }
    }

    fn pop(&self) -> Option<u8> {
        let tail = self.tail.load(Ordering::Relaxed) as usize;
        let head = self.head.load(Ordering::Acquire) as usize;
        if tail == head {
            return None;
        }
        let b = unsafe { (*self.buf.0.get())[tail] };
        self.tail.store(((tail + 1) % UART_RING_LEN) as u8, Ordering::Release);
        Some(b)
    }
}

static UART1_RX_RING: UartRxRing = UartRxRing::new();
static UART5_RX_RING: UartRxRing = UartRxRing::new();

#[inline]
unsafe fn lpuart_drain_and_clear(base: usize, ring: &UartRxRing) {
    unsafe {
        let stat = mmio_read32(base + LPUART_STAT);
        if (stat & 0x001F_0000) != 0 {
            // Clear IDLE/OR/NF/FE/PF W1C flags so IRQ cannot storm on framing errors.
            mmio_write32(base + LPUART_STAT, stat & 0x001F_0000);
        }
        while (mmio_read32(base + LPUART_STAT) & (1 << 21)) != 0 {
            let b = (mmio_read32(base + LPUART_DATA) & 0xFF) as u8;
            ring.push(b);
        }
    }
}

/// Services LPUART1 (DIN/TRS MIDI 31.25 kbps) RX interrupt and clears status flags.
pub unsafe fn handle_lpuart1_irq() {
    unsafe { lpuart_drain_and_clear(LPUART1_BASE, &UART1_RX_RING) };
}

/// Enables or disables LPUART1 (`0x4018_4000`) RX + interrupt at runtime (used when switching
/// `EXP/FS` jack between `Dual FS` / `Ext EXP` and `TRS MIDI IN`). Clears stale FIFO/error flags.
pub unsafe fn set_lpuart1_rx_enabled(enabled: bool) {
    unsafe {
        let mask = (1u32 << 18) | (1u32 << 21); // RE | RIE
        if enabled {
            mmio_write32(LPUART1_BASE + LPUART_STAT, 0x001F_0000);
            while (mmio_read32(LPUART1_BASE + LPUART_STAT) & (1 << 21)) != 0 {
                let _ = mmio_read32(LPUART1_BASE + LPUART_DATA);
            }
            while UART1_RX_RING.pop().is_some() {}
            mmio_modify32(LPUART1_BASE + LPUART_CTRL, |c| c | mask);
        } else {
            mmio_modify32(LPUART1_BASE + LPUART_CTRL, |c| c & !mask);
            mmio_write32(LPUART1_BASE + LPUART_STAT, 0x001F_0000);
            while UART1_RX_RING.pop().is_some() {}
        }
    }
}

/// Services LPUART5 (115.2 kbps PMU UART) RX interrupt and clears status flags.
pub unsafe fn handle_lpuart5_irq() {
    unsafe { lpuart_drain_and_clear(LPUART5_BASE, &UART5_RX_RING) };
}

/// Pops next received LPUART1 MIDI byte from the ISR-fed ring.
pub fn poll_uart1_midi_byte() -> Option<u8> {
    UART1_RX_RING.pop()
}

/// Reads discrete footswitch/panel pins verified via RE (`GPIO1[19..20]`, `GPIO3[2..3]`, `GPIO2[26]`).
/// Bitmask is active-high (1 = pressed, assuming external pull-ups / active-low switches).
pub unsafe fn read_discrete_switches() -> u8 {
    let mut mask = 0u8;
    unsafe {
        if !gpio_read_pin(GPIO1_BASE, 19) {
            mask |= 1 << 0;
        }
        if !gpio_read_pin(GPIO1_BASE, 20) {
            mask |= 1 << 1;
        }
        if !gpio_read_pin(GPIO3_BASE, 2) {
            mask |= 1 << 2;
        }
        if !gpio_read_pin(GPIO3_BASE, 3) {
            mask |= 1 << 3;
        }
        if !gpio_read_pin(GPIO2_BASE, 26) {
            mask |= 1 << 4;
        }
    }
    mask
}
