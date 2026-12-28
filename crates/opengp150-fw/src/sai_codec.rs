// SPDX-License-Identifier: GPL-3.0-only
// OpenGP150-FW — Clean-room bit-bang I2C (GPIO3[4]/GPIO3[5]), ES7243E/ES8156 codec init & SAI1 driver.
// Extracted from GP-150 routines FUN_00004728, FUN_00002e80, FUN_000033ba, FUN_000085c8, FUN_0001483c,
// FUN_00014a50, FUN_000146e6, FUN_00014daa, FUN_00021468, FUN_00021614, FUN_0002140c.

use crate::edma::{self, Tcd};
use crate::hal::{dsb, mmio_modify32, mmio_read32, mmio_write32};
use crate::iomuxc::{
    enable_sai_mclk_pad, gpio_read_pin, gpio_set_output, gpio_write_pin, prepare_codec_probe_pad,
    GPIO1_BASE, GPIO3_BASE,
};

pub const SAI1_BASE: usize = 0x4038_4000;

const GPIO_CODEC_RST_PIN: u8 = 28; // GPIO1[28]
const GPIO_I2C_SCL_PIN: u8 = 4;    // GPIO3[4]
const GPIO_I2C_SDA_PIN: u8 = 5;    // GPIO3[5]

const ES7243E_I2C_8BIT: u8 = 0x20;
const ES7243_ALT_I2C_8BIT: u8 = 0x26;
const ES8156_I2C_8BIT: u8 = 0x10;
const ES8156_ALT_I2C_8BIT: u8 = 0x12;

// SAI1 register offsets per IMXRT106x RM (`0x4038_4000`) & FUN_00014daa
const SAI_TCSR: usize = SAI1_BASE + 0x08;
const SAI_TCR1: usize = SAI1_BASE + 0x0C;
const SAI_TCR2: usize = SAI1_BASE + 0x10;
const SAI_TCR3: usize = SAI1_BASE + 0x14;
const SAI_TCR4: usize = SAI1_BASE + 0x18;
const SAI_TCR5: usize = SAI1_BASE + 0x1C;
const SAI_TDR0: usize = SAI1_BASE + 0x20;
const SAI_TFR0: usize = SAI1_BASE + 0x40;
const SAI_TMR: usize = SAI1_BASE + 0x60;

const SAI_RCSR: usize = SAI1_BASE + 0x88;
const SAI_RCR1: usize = SAI1_BASE + 0x8C;
const SAI_RCR2: usize = SAI1_BASE + 0x90;
const SAI_RCR3: usize = SAI1_BASE + 0x94;
const SAI_RCR4: usize = SAI1_BASE + 0x98;
const SAI_RCR5: usize = SAI1_BASE + 0x9C;
const SAI_RDR0: usize = SAI1_BASE + 0xA0;
const SAI_RFR0: usize = SAI1_BASE + 0xC0;
const SAI_RMR: usize = SAI1_BASE + 0xE0;

// i.MX RT1062 DMAMUX Table 4-3 + V1.1.1 FUN_00004728/FUN_00014aec:
// ch 10 = SAI1 RX (DMAMUX src 19 / 0x13), ch 26 = SAI1 TX (DMAMUX src 20 / 0x14).
pub const SAI1_RX_EDMA_CH: u8 = 10;
pub const SAI1_TX_EDMA_CH: u8 = 26;
const DMAMUX_SRC_SAI1_RX: u32 = 19; // 0x13 (0x113 & 0x7F in FUN_00004728)
const DMAMUX_SRC_SAI1_TX: u32 = 20; // 0x14 (0x114 & 0x7F in FUN_00004728)

/// GPIO bit-bang I2C bus on `GPIO3[4]` (SCL) and `GPIO3[5]` (SDA) (`FUN_0001483c` / `FUN_00014a50`).
pub struct BitBangI2c {
    half_delay: u16,
}

impl BitBangI2c {
    /// Initializes bit-bang I2C pins (`GPIO3[4]`/`GPIO3[5]`) at `bus_hz` (400 kHz on GP-150).
    pub unsafe fn new(core_clock_hz: u32, bus_hz: u32) -> Self {
        let half_delay = ((core_clock_hz >> 1) / bus_hz.max(1)).max(8) as u16;
        unsafe {
            gpio_set_output(GPIO3_BASE, GPIO_I2C_SCL_PIN, true);
            gpio_set_output(GPIO3_BASE, GPIO_I2C_SDA_PIN, true);
            gpio_write_pin(GPIO3_BASE, GPIO_I2C_SCL_PIN, true);
            delay_cycles((half_delay >> 1) as u32);
            gpio_write_pin(GPIO3_BASE, GPIO_I2C_SDA_PIN, true);
        }
        Self { half_delay }
    }

    #[inline(always)]
    fn delay_quarter(&self) {
        delay_cycles(((self.half_delay >> 2) as u32).max(40));
    }

    #[inline(always)]
    fn delay_eighth(&self) {
        delay_cycles(((self.half_delay >> 3) as u32).max(20));
    }

    #[inline(always)]
    fn delay_half(&self) {
        delay_cycles(((self.half_delay >> 1) as u32).max(80));
    }

    unsafe fn start(&self) {
        unsafe {
            gpio_set_output(GPIO3_BASE, GPIO_I2C_SDA_PIN, true);
            gpio_write_pin(GPIO3_BASE, GPIO_I2C_SDA_PIN, true);
            gpio_write_pin(GPIO3_BASE, GPIO_I2C_SCL_PIN, true);
            self.delay_half();
            gpio_write_pin(GPIO3_BASE, GPIO_I2C_SDA_PIN, false);
            self.delay_half();
            gpio_write_pin(GPIO3_BASE, GPIO_I2C_SCL_PIN, false);
        }
    }

    unsafe fn stop(&self) {
        unsafe {
            gpio_set_output(GPIO3_BASE, GPIO_I2C_SDA_PIN, true);
            self.delay_eighth();
            gpio_write_pin(GPIO3_BASE, GPIO_I2C_SDA_PIN, false);
            self.delay_quarter();
            gpio_write_pin(GPIO3_BASE, GPIO_I2C_SCL_PIN, true);
            self.delay_half();
            gpio_write_pin(GPIO3_BASE, GPIO_I2C_SDA_PIN, true);
            self.delay_half();
        }
    }

    /// Writes 8 bits MSB-first and returns `true` if slave pulled SDA low on ACK (`FUN_000146e6`).
    unsafe fn write_byte(&self, mut byte: u8) -> bool {
        unsafe {
            for _ in 0..8 {
                self.delay_eighth();
                gpio_write_pin(GPIO3_BASE, GPIO_I2C_SDA_PIN, (byte & 0x80) != 0);
                byte <<= 1;
                self.delay_eighth();
                gpio_write_pin(GPIO3_BASE, GPIO_I2C_SCL_PIN, true);
                self.delay_half();
                gpio_write_pin(GPIO3_BASE, GPIO_I2C_SCL_PIN, false);
            }
            self.delay_quarter();
            gpio_set_output(GPIO3_BASE, GPIO_I2C_SDA_PIN, false);
            dsb();
            self.delay_quarter();
            gpio_write_pin(GPIO3_BASE, GPIO_I2C_SCL_PIN, true);
            self.delay_half();
            let ack = !gpio_read_pin(GPIO3_BASE, GPIO_I2C_SDA_PIN);
            gpio_write_pin(GPIO3_BASE, GPIO_I2C_SCL_PIN, false);
            self.delay_quarter();
            gpio_set_output(GPIO3_BASE, GPIO_I2C_SDA_PIN, true);
            ack
        }
    }

    pub unsafe fn probe(&self, addr_8bit: u8) -> bool {
        unsafe {
            self.start();
            let ack = self.write_byte(addr_8bit & 0xFE);
            self.stop();
            ack
        }
    }

    /// Reads 8 bits MSB-first and sends ACK (`send_ack=true`) or NACK (`false`).
    unsafe fn read_byte(&self, send_ack: bool) -> u8 {
        let mut out = 0u8;
        unsafe {
            gpio_set_output(GPIO3_BASE, GPIO_I2C_SDA_PIN, false);
            dsb();
            for _ in 0..8 {
                self.delay_quarter();
                gpio_write_pin(GPIO3_BASE, GPIO_I2C_SCL_PIN, true);
                self.delay_half();
                out = (out << 1) | u8::from(gpio_read_pin(GPIO3_BASE, GPIO_I2C_SDA_PIN));
                gpio_write_pin(GPIO3_BASE, GPIO_I2C_SCL_PIN, false);
                self.delay_quarter();
            }
            gpio_set_output(GPIO3_BASE, GPIO_I2C_SDA_PIN, true);
            gpio_write_pin(GPIO3_BASE, GPIO_I2C_SDA_PIN, !send_ack);
            self.delay_quarter();
            gpio_write_pin(GPIO3_BASE, GPIO_I2C_SCL_PIN, true);
            self.delay_half();
            gpio_write_pin(GPIO3_BASE, GPIO_I2C_SCL_PIN, false);
            self.delay_quarter();
            gpio_write_pin(GPIO3_BASE, GPIO_I2C_SDA_PIN, true);
        }
        out
    }

    pub unsafe fn write_reg(&self, addr_8bit: u8, reg: u8, val: u8) -> bool {
        for _ in 0..3 {
            unsafe {
                self.start();
                let ok = self.write_byte(addr_8bit & 0xFE)
                    && self.write_byte(reg)
                    && self.write_byte(val);
                self.stop();
                if ok {
                    return true;
                }
                self.delay_half();
            }
        }
        false
    }

    pub unsafe fn read_reg(&self, addr_8bit: u8, reg: u8) -> Option<u8> {
        for _ in 0..3 {
            unsafe {
                self.start();
                let w_ok = self.write_byte(addr_8bit & 0xFE) && self.write_byte(reg);
                if !w_ok {
                    self.stop();
                    self.delay_half();
                    continue;
                }
                self.start();
                if !self.write_byte((addr_8bit & 0xFE) | 1) {
                    self.stop();
                    self.delay_half();
                    continue;
                }
                let val = self.read_byte(false);
                self.stop();
                return Some(val);
            }
        }
        None
    }
}

#[inline(never)]
fn delay_cycles(mut n: u32) {
    while n != 0 {
        n -= 1;
        unsafe {
            core::arch::asm!("nop", options(nomem, nostack));
        }
    }
}

fn delay_us(core_clock_hz: u32, us: u32) {
    // At ~3 CPU cycles per `nop` + loop iteration, (core_clock_hz / 3_000_000) ticks/us.
    let iters_per_us = (core_clock_hz / 3_000_000).max(100);
    delay_cycles(us.saturating_mul(iters_per_us));
}

/// Initializes ES7243E ADC at 8-bit `0x20` (`FUN_00002e80`).
/// When `codec_is_master` is true (stock V1.1.1 default), writes `reg 0x00 = 0xC0` so ES7243E drives
/// BCLK & LRCK; when false (SAI1-master fallback), writes `reg 0x00 = 0x80` to avoid clock contention.
unsafe fn init_es7243e(
    i2c: &BitBangI2c,
    mclk_hz: u32,
    sample_rate_hz: u32,
    codec_is_master: bool,
) -> bool {
    let ratio = mclk_hz / sample_rate_hz.max(1);
    let bclk_div = (ratio / 64).saturating_sub(1) as u8 & 0x7F; // 32-bit stereo = 64 bits
    let lrck_m1 = ratio.saturating_sub(1);
    let reg7 = ((lrck_m1 >> 8) & 0x0F) as u8;
    let reg8 = (lrck_m1 & 0xFF) as u8;
    let reg0_final: u8 = if codec_is_master { 0xC0 } else { 0x80 };

    let seq: &[(u8, u8)] = &[
        (0x01, 0x3A),
        (0x00, 0x80),
        (0x04, 0x02),
        (0x04, 0x00),
        (0xF9, 0x01),
        (0x00, 0x1E),
        (0x01, 0x00),
        (0x02, 0x00),
        (0x03, 0x20),
        (0x0D, 0x30),
        (0xF9, 0x00),
        (0x04, 0x02),
        (0x04, 0x00),
        (0x05, 0x00),
        (0x06, bclk_div),
        (0x07, reg7),
        (0x08, reg8),
        (0x09, 0xC5),
        (0x0A, 0x81),
        (0x0B, 0x00), // format 0 (I2S) | slot bits 0 (32b -> cVar41=0)
        (0x0E, 0xBF),
        (0x0F, 0xA0),
        (0x10, 0x18),
        (0x11, 0x16),
        (0x14, 0x0C),
        (0x15, 0x0D),
        (0x17, 0x02),
        (0x18, 0x26),
        (0x19, 0x77),
        (0x1A, 0xF4),
        (0x1B, 0x66),
        (0x1C, 0x44),
        (0x1E, 0x00),
        (0x1F, 0x0C),
        (0x20, 0x10),
        (0x21, 0x10),
        (0x00, reg0_final), // state enable: 0xC0 master (`FUN_00002e4c` byte 0x12=1), 0x80 slave
        (0x01, 0x3A),
        (0x16, 0x3F),
        (0x16, 0x00),
    ];

    let mut ok = true;
    for &(reg, val) in seq {
        ok &= unsafe { i2c.write_reg(ES7243E_I2C_8BIT, reg, val) };
    }
    ok
}

/// Initializes alternate ES7243 ADC variant at 8-bit `0x26` (`FUN_00004728` + `FUN_000033ba`).
unsafe fn init_es7243_alt(i2c: &BitBangI2c, codec_is_master: bool) -> bool {
    // Stock V1.1.1 FUN_00004728 (`0x4852`, `0x4862`) + FUN_000033ba (`0x33ce..0x34e2`):
    // - reg 0x00 = (MCLK_DIV=/2 << 5) | (SOFT_MODE=1 << 1) | MS -> 0x23 (master) / 0x22 (slave).
    //   Writing 0x00 left ES7243 in slave mode AND ran its modulator at 2x speed (96 kHz)!
    // - reg 0x08 = (0x08 << 1) | PGA_EN(1) = 0x11 ALWAYS (bit 0 is PGA enable, NOT master/slave).
    let reg0: u8 = if codec_is_master { 0x23 } else { 0x22 };
    let seq: &[(u8, u8)] = &[
        (0x00, reg0),
        (0x05, 0x1B),
        (0x06, 0x10),
        (0x01, 0x00),
        (0x02, 0x10),
        (0x03, 0x04),
        (0x04, 0x02),
        (0x0D, 0xA0),
        (0x08, 0x11),
        (0x07, 0xC0),
        (0x09, 0x00),
        (0x06, 0x00),
        (0x05, 0x13),
    ];
    let mut ok = true;
    for &(reg, val) in seq {
        ok &= unsafe { i2c.write_reg(ES7243_ALT_I2C_8BIT, reg, val) };
    }
    ok
}

#[derive(Clone, Copy, Default)]
pub struct CodecProbeStatus {
    pub es7243e_found: bool,
    pub es7243_alt_found: bool,
    pub es8156_ok: bool,
    pub es8156_reg12: u8,
    pub es8156_reg13: u8,
    pub adc_pga_reg: u8,
    pub adc_ctl1_reg: u8,
}

/// Probes & initializes ES7243E/ES7243 ADC and ES8156 DAC (`FUN_00004728`).
pub unsafe fn init_codecs(
    core_clock_hz: u32,
    mclk_hz: u32,
    sample_rate_hz: u32,
    codec_is_master: bool,
) -> CodecProbeStatus {
    let mut status = CodecProbeStatus::default();
    unsafe {
        // Use 200 kHz bit-bang I2C so SDA/SCL setup/hold margins comfortably meet 400 kHz codec limits.
        let i2c = BitBangI2c::new(core_clock_hz, 200_000);
        // Match stock V1.1.1 `0x4814`: drive `GPIO1[28]` (`GPIO_AD_B1_12`) LOW before I2C probe, then
        // switch it to ALT3 (`SAI1_RX_DATA00`) immediately after codec init.
        prepare_codec_probe_pad();
        gpio_write_pin(GPIO1_BASE, GPIO_CODEC_RST_PIN, false);
        delay_us(core_clock_hz, 10_000);

        if i2c.probe(ES7243E_I2C_8BIT) {
            status.es7243e_found = init_es7243e(&i2c, mclk_hz, sample_rate_hz, codec_is_master);
            status.adc_pga_reg = 0x10;
            status.adc_ctl1_reg = 0x30;
        } else if i2c.probe(ES7243_ALT_I2C_8BIT) {
            status.es7243_alt_found = init_es7243_alt(&i2c, codec_is_master);
            status.adc_pga_reg = 0x11;
            status.adc_ctl1_reg = 0xA0;
        }

        enable_sai_mclk_pad();
        delay_us(core_clock_hz, 10_000);
        // Configure ES8156 DAC (`0x10` 8-bit / fallback `0x12`):
        // - `reg 0x12 = 0x00`: explicitly disable hardware automute (POR default `0x04` gates quiet sustain!)
        // - `reg 0x13 = 0x10`: unmute DAC output matching stock `FUN_000085c8`.
        let dac_addr = if i2c.probe(ES8156_I2C_8BIT) {
            ES8156_I2C_8BIT
        } else if i2c.probe(ES8156_ALT_I2C_8BIT) {
            ES8156_ALT_I2C_8BIT
        } else {
            ES8156_I2C_8BIT
        };
        let r12_ok = i2c.write_reg(dac_addr, 0x12, 0x00);
        let r13_ok = i2c.write_reg(dac_addr, 0x13, 0x10);
        status.es8156_ok = r12_ok && r13_ok;
        status.es8156_reg12 = if r12_ok { 0x00 } else { 0xFF };
        status.es8156_reg13 = if r13_ok { 0x10 } else { 0xFF };
        // Allow ES7243/ES7243E BCLK/LRCK & ES8156 unmute ramp to settle before starting SAI1 eDMA.
        delay_us(core_clock_hz, 2_000);
    }
    status
}

/// Updates the ES7243/ES7243E hardware ADC PGA gain safely (never enables ALC or hardware noise gate).
/// NOTE: Hardware PGA is intentionally kept at stock calibrated unity (`0x11` on ES7243 alt / `0x10` on
/// ES7243E) during runtime so `DualAdcInput`'s 10.01x dual-gain crossfade and software `input_level_db`
/// stay exact; on ES7243E (`0x20`), `0x08` is the LRCK clock divider, NOT PGA gain (gain is `0x20`/`0x21`).
#[allow(dead_code)]
pub unsafe fn set_adc_pga_trim(core_clock_hz: u32, trim_db: i8, es7243_alt: bool) -> u8 {
    let clamped = trim_db.clamp(-20, 12);
    let step = (8 + (clamped + 1) / 3).clamp(0, 14) as u8;
    let i2c = unsafe { BitBangI2c::new(core_clock_hz, 200_000) };
    if es7243_alt {
        let reg_val = (step << 1) | 1;
        let _ = unsafe { i2c.write_reg(ES7243_ALT_I2C_8BIT, 0x08, reg_val) };
        reg_val
    } else {
        // ES7243E (`0x20`): PGA1/PGA2 gain are registers `0x20` and `0x21`, never `0x08` (LRCK div!).
        let reg_val = (0x10i32 + (clamped / 3) as i32).clamp(0x00, 0x1F) as u8;
        let _ = unsafe { i2c.write_reg(ES7243E_I2C_8BIT, 0x20, reg_val) };
        let _ = unsafe { i2c.write_reg(ES7243E_I2C_8BIT, 0x21, reg_val) };
        reg_val
    }
}

/// Re-asserts and reads back ES8156 `reg 0x12` (automute OFF = `0x00`) and `reg 0x13` (unmute = `0x10`)
/// AFTER SAI1 BCLK/LRCK clocks are running so POR automute can never stay latched on quiet sustain.
pub unsafe fn verify_disable_dac_automute(core_clock_hz: u32) -> (u8, u8) {
    unsafe {
        let i2c = BitBangI2c::new(core_clock_hz, 200_000);
        let dac_addr = if i2c.probe(ES8156_I2C_8BIT) {
            ES8156_I2C_8BIT
        } else if i2c.probe(ES8156_ALT_I2C_8BIT) {
            ES8156_ALT_I2C_8BIT
        } else {
            return (0xFF, 0xFF);
        };
        let mut r12 = 0xFFu8;
        let mut r13 = 0xFFu8;
        for _ in 0..3 {
            let _ = i2c.write_reg(dac_addr, 0x12, 0x00);
            let _ = i2c.write_reg(dac_addr, 0x13, 0x10);
            delay_us(core_clock_hz, 500);
            r12 = i2c.read_reg(dac_addr, 0x12).unwrap_or(0xFF);
            r13 = i2c.read_reg(dac_addr, 0x13).unwrap_or(0xFF);
            if r12 == 0x00 && r13 == 0x10 {
                break;
            }
        }
        (r12, r13)
    }
}

/// Initializes SAI1 (`0x4038_4000`) for 32-bit stereo I2S full-duplex audio (`FUN_00014daa` + `FUN_00021468` + `FUN_00021614`).
///
/// When `sai_is_master == false` (matching stock V1.1.1 `[0x30318] = 0x00200100`), both TX & RX run as
/// I2S slave (`MSEL=0, BCD=0, FSD=0`, `RCR2.SYNC=1`) receiving BCLK/LRCK from ES7243E/ES7243.
/// When `sai_is_master == true` (fallback when ES7243E is configured as slave), TX generates BCLK/LRCK
/// (`MSEL=1, BCD=1, FSD=1, DIV=bclk_div`) while RX remains synchronous to TX (`BCD=0, FSD=0`).
pub unsafe fn init_sai1_i2s(
    mclk_hz: u32,
    sample_rate_hz: u32,
    enable_dma_reqs: bool,
    sai_is_master: bool,
) {
    let bclk_hz = sample_rate_hz.max(1) * 64;
    let mut div = (mclk_hz / bclk_hz).max(2);
    if mclk_hz / div > bclk_hz {
        div += 1;
    }
    let bclk_div = ((div >> 1).saturating_sub(1)) & 0xFF;

    unsafe {
        // Software reset & clear TX/RX control registers while disabled.
        mmio_write32(SAI_TCSR, 0x0300_0000); // FR | SR
        mmio_write32(SAI_TCSR, 0);
        mmio_write32(SAI_RCSR, 0x0300_0000);
        mmio_write32(SAI_RCSR, 0);
        dsb();

        let (tcr2, rcr2, tcr4, rcr4) = if sai_is_master {
            let t2 = (1 << 26) | (1 << 25) | (1 << 24) | bclk_div; // MSEL=1, BCP=1, BCD=1
            let r2 = (1 << 30) | (1 << 26) | (1 << 25); // SYNC=1, MSEL=1, BCP=1, BCD=0
            let base4 = (1 << 28) // FCONT
                | (2 << 26)       // FCOMB = 2 (combine enabled RX data lines into RDR0: [L0, L1, L2, R0, R1, R2])
                | (1 << 16)       // FRSZ = 2 words - 1
                | (31 << 8)       // SYWD = 32 - 1
                | (1 << 4)        // MF
                | (1 << 3)        // FSE
                | (1 << 1);       // FSP
            (t2, r2, base4 | 1, base4)
        } else {
            // Exact match to stock V1.1.1 (`0x21468` / `0x21838` with `[0x30318]`: MSEL=0, Slave, RX Sync, FCOMB=2).
            let t2 = 1 << 25; // MSEL=0, BCP=1, BCD=0 (slave), DIV=0
            let r2 = (1 << 30) | (1 << 25); // SYNC=1, MSEL=0, BCP=1, BCD=0
            let base4 = (1 << 28) // FCONT
                | (2 << 26)       // FCOMB = 2 (`0x0800_0000`, stock `0x3036c`/`0x303a0`: 3-line RX FIFO combine)
                | (1 << 16)       // FRSZ = 2 words - 1
                | (31 << 8)       // SYWD = 32 - 1
                | (1 << 4)        // MF
                | (1 << 3)        // FSE
                | (1 << 1);       // FSP (FSD = 0 slave)
            (t2, r2, base4, base4)
        };
        let word_bits = (31u32 << 24) | (31u32 << 16) | (31u32 << 8); // WNW | W0W | FBT = 31

        // TX & RX watermarks = 4 (keeps TX/RX DMA phase skew small so audio ISR holds maximum deadline headroom).
        mmio_write32(SAI_TCR1, 4);
        mmio_write32(SAI_TCR2, tcr2);
        mmio_write32(SAI_TCR3, 1 << 16); // TCE channel 0
        mmio_write32(SAI_TCR4, tcr4);
        mmio_write32(SAI_TCR5, word_bits);
        mmio_write32(SAI_TMR, 0);

        // RX (synchronous to TX per `FUN_00021468`: SYNC = 0b01 << 30, 3 RX lines enabled: DATA00=Guitar, DATA01=BT Audio, DATA02=TRRS Headset Mic)
        mmio_write32(SAI_RCR1, 4);
        mmio_write32(SAI_RCR2, rcr2);
        mmio_write32(SAI_RCR3, 0x0007_0000); // RCE channels 0, 1, 2 (`0x3039c`)
        mmio_write32(SAI_RCR4, rcr4);
        mmio_write32(SAI_RCR5, word_bits);
        mmio_write32(SAI_RMR, 0);

        if enable_dma_reqs {
            mmio_modify32(SAI_RCSR, |v| (v & 0xFFE3_FFFF) | 1); // FRDE; streams armed by start_sai1_edma
            mmio_modify32(SAI_TCSR, |v| (v & 0xFFE3_FFFF) | 1); // FRDE
        } else {
            // Match stock V1.1.1 `FUN_0002140c` + `FUN_000217e4`: enable TX first, then RX (no BCE).
            mmio_modify32(SAI_TCSR, |v| (v & 0xFFE3_FFFF) | (1 << 31));
            mmio_modify32(SAI_RCSR, |v| (v & 0xFFE3_FFFF) | (1 << 31));
        }
        dsb();
    }
}

/// Clears any latched SAI1 TX/RX error flags (WSF, SEF, FEF) so streaming recovers cleanly after flash pauses.
#[inline]
pub unsafe fn clear_sai1_errors() {
    unsafe {
        mmio_modify32(SAI_TCSR, |v| v | 0x001C_0000);
        mmio_modify32(SAI_RCSR, |v| v | 0x001C_0000);
    }
}

/// Returns `true` if SAI1 TX or RX has latched `SEF` (`bit 19`) or `FEF` (`bit 18`) FIFO error.
#[inline]
pub unsafe fn sai1_has_fifo_error() -> bool {
    unsafe { ((mmio_read32(SAI_TCSR) | mmio_read32(SAI_RCSR)) & 0x000C_0000) != 0 }
}

/// Clears SAI1 TX/RX error flags only when SEF (`bit 19`) or FEF (`bit 18`) is actually latched,
/// avoiding needless TCSR/RCSR RMW traffic on normal word-start (`WSF`) interrupts.
#[inline(always)]
pub unsafe fn clear_sai1_errors_if_set() -> bool {
    unsafe {
        let mut had_err = false;
        let t = mmio_read32(SAI_TCSR);
        if (t & 0x000C_0000) != 0 {
            had_err = true;
            mmio_write32(SAI_TCSR, (t & 0xFFE3_FFFF) | 0x000C_0000);
        }
        let r = mmio_read32(SAI_RCSR);
        if (r & 0x000C_0000) != 0 {
            had_err = true;
            mmio_write32(SAI_RCSR, (r & 0xFFE3_FFFF) | 0x000C_0000);
        }
        had_err
    }
}

/// Programs DMAMUX channels `10` (SAI1 RX src `19`) and `26` (SAI1 TX src `20`), loads ping-pong TCDs,
/// and starts synchronous RX/TX SAI1 DMA streaming (RX triggers IRQ on both half and major completion).
pub unsafe fn start_sai1_edma(
    tx_buf: *const i32,
    rx_buf: *mut i32,
    tx_total_words: u16,
    rx_total_words: u16,
) {
    let tx_tcd = Tcd {
        saddr: tx_buf as u32,
        soff: 4,
        attr: Tcd::attr_sizes(2, 2),
        nbytes_mloffno: 4,
        slast: -((tx_total_words as i32) * 4),
        daddr: SAI_TDR0 as u32,
        doff: 0,
        citer_elinkno: tx_total_words,
        dlast_sga: 0,
        csr: 0,
        biter_elinkno: tx_total_words,
    };
    let rx_tcd = Tcd {
        saddr: SAI_RDR0 as u32,
        soff: 0,
        attr: Tcd::attr_sizes(2, 2),
        nbytes_mloffno: 4,
        slast: 0,
        daddr: rx_buf as u32,
        doff: 4,
        citer_elinkno: rx_total_words,
        dlast_sga: -((rx_total_words as i32) * 4),
        csr: Tcd::CSR_INTHALF | Tcd::CSR_INTMAJOR,
        biter_elinkno: rx_total_words,
    };

    unsafe {
        // Disable SAI TX/RX + BCE + DMA requests first, wait for frame-end TE/RE deassertion,
        // then assert FIFO Reset (FR) so FCOMB=2 3-line word alignment never stays shifted.
        mmio_modify32(SAI_TCSR, |v| v & !((1 << 31) | (1 << 28) | 1));
        mmio_modify32(SAI_RCSR, |v| v & !((1 << 31) | (1 << 28) | 1));
        let _ = crate::hal::spin_wait_mask32(SAI_TCSR, 1 << 31, false, 64_000);
        let _ = crate::hal::spin_wait_mask32(SAI_RCSR, 1 << 31, false, 64_000);
        mmio_modify32(SAI_TCSR, |v| v | (1 << 25) | (0x7 << 18));
        mmio_modify32(SAI_RCSR, |v| v | (1 << 25) | (0x7 << 18));
        mmio_modify32(SAI_TCSR, |v| v & !(1 << 25));
        mmio_modify32(SAI_RCSR, |v| v & !(1 << 25));

        edma::disable_request(SAI1_TX_EDMA_CH);
        edma::disable_request(SAI1_RX_EDMA_CH);
        edma::clear_interrupt(SAI1_TX_EDMA_CH);
        edma::clear_interrupt(SAI1_RX_EDMA_CH);
        edma::clear_all_errors();
        edma::route_channel(SAI1_TX_EDMA_CH, DMAMUX_SRC_SAI1_TX, false);
        edma::route_channel(SAI1_RX_EDMA_CH, DMAMUX_SRC_SAI1_RX, false);
        edma::write_tcd(SAI1_TX_EDMA_CH, &tx_tcd);
        edma::write_tcd(SAI1_RX_EDMA_CH, &rx_tcd);
        dsb();
        edma::enable_request(SAI1_RX_EDMA_CH);
        edma::enable_request(SAI1_TX_EDMA_CH);

        // Enable FIFO DMA requests first and wait for TX eDMA to pre-fill TX FIFO before starting clocks.
        mmio_modify32(SAI_RCSR, |v| (v & 0xFFE3_FFFF) | 1);
        mmio_modify32(SAI_TCSR, |v| (v & 0xFFE3_FFFF) | 1);
        for _ in 0..1024 {
            if ((mmio_read32(SAI_TFR0) >> 16) & 0x3F) >= 4 {
                break;
            }
        }
        // Match stock V1.1.1 `FUN_00014daa` (`0x14e70` -> `0x2140c` + `0x14e78` -> `0x217e4`):
        // When RCR2.SYNC == 1, enable TX (`TCSR.TE`) FIRST, then RX (`RCSR.RE`, no BCE), then clear FEF.
        mmio_modify32(SAI_TCSR, |v| (v & 0xFFE3_FFFF) | (1 << 31));
        mmio_modify32(SAI_RCSR, |v| (v & 0xFFE3_FFFF) | (1 << 31));
        mmio_modify32(SAI_RCSR, |v| (v & 0xFFE3_FFFF) | (1 << 18));
        mmio_modify32(SAI_TCSR, |v| (v & 0xFFE3_FFFF) | (1 << 18));
        dsb();
    }
}

/// Cleanly mutes the ES8156 DAC and stops SAI1 eDMA + I2S clocks before DFU / reboot
/// so no stale sample loop or high-pitched glitch noise ever plays during reset.
pub unsafe fn stop_audio_and_mute_dac(core_clock_hz: u32) {
    unsafe {
        // 1) Mute ES8156 DAC output over bit-bang I2C before halting I2S clocks.
        let i2c = BitBangI2c::new(core_clock_hz, 200_000);
        let dac_addr = if i2c.probe(ES8156_I2C_8BIT) {
            Some(ES8156_I2C_8BIT)
        } else if i2c.probe(ES8156_ALT_I2C_8BIT) {
            Some(ES8156_ALT_I2C_8BIT)
        } else {
            None
        };
        if let Some(addr) = dac_addr {
            // reg 0x13 = 0x16 (DAC soft mute + SDOUT mute), reg 0x14 = 0x00 (-95.5 dB).
            let _ = i2c.write_reg(addr, 0x13, 0x16);
            let _ = i2c.write_reg(addr, 0x14, 0x00);
            delay_us(core_clock_hz, 2_000);
        }

        // 2) Stop SAI1 eDMA requests and clear pending interrupts.
        edma::disable_request(SAI1_TX_EDMA_CH);
        edma::disable_request(SAI1_RX_EDMA_CH);
        edma::clear_interrupt(SAI1_TX_EDMA_CH);
        edma::clear_interrupt(SAI1_RX_EDMA_CH);

        // 3) Disable SAI1 TX/RX + BCE + DMA requests, wait for frame end, then reset FIFOs.
        mmio_modify32(SAI_TCSR, |v| v & !((1 << 31) | (1 << 28) | 1));
        mmio_modify32(SAI_RCSR, |v| v & !((1 << 31) | (1 << 28) | 1));
        let _ = crate::hal::spin_wait_mask32(SAI_TCSR, 1 << 31, false, 64_000);
        let _ = crate::hal::spin_wait_mask32(SAI_RCSR, 1 << 31, false, 64_000);
        mmio_modify32(SAI_TCSR, |v| v | (1 << 25) | (0x7 << 18));
        mmio_modify32(SAI_RCSR, |v| v | (1 << 25) | (0x7 << 18));
        mmio_modify32(SAI_TCSR, |v| v & !(1 << 25));
        mmio_modify32(SAI_RCSR, |v| v & !(1 << 25));
        dsb();
    }
}

/// Captures a 32-byte snapshot of live codec probe flags, headphone/BT/USB/PMU state, SAI1 FIFOs, and eDMA state.
pub unsafe fn audio_hw_diag_bytes(
    codec: CodecProbeStatus,
    sai_is_master: bool,
    recoveries: u8,
    hp_flags: u8,
    hp_mode: u8,
    extra_hi_nibble: u8,
) -> [u8; 32] {
    let mut out = [0u8; 32];
    out[0] = u8::from(codec.es7243e_found)
        | (u8::from(codec.es7243_alt_found) << 1)
        | (u8::from(codec.es8156_ok) << 2)
        | (u8::from(sai_is_master) << 3)
        | ((extra_hi_nibble & 0x0F) << 4);
    out[1] = recoveries;
    out[2] = hp_flags;
    out[3] = hp_mode;
    unsafe {
        out[4..8].copy_from_slice(&mmio_read32(SAI_TCSR).to_le_bytes());
        out[8..12].copy_from_slice(&mmio_read32(SAI_RCSR).to_le_bytes());
        out[12..16].copy_from_slice(&mmio_read32(SAI_TFR0).to_le_bytes());
        out[16..20].copy_from_slice(&mmio_read32(SAI_RFR0).to_le_bytes());
        out[20..24].copy_from_slice(&edma::erq_mask().to_le_bytes());
        out[24..28].copy_from_slice(&edma::err_mask().to_le_bytes());
        out[28..30].copy_from_slice(&edma::channel_citer(SAI1_RX_EDMA_CH).to_le_bytes());
        out[30..32].copy_from_slice(&edma::channel_citer(SAI1_TX_EDMA_CH).to_le_bytes());
    }
    out
}
