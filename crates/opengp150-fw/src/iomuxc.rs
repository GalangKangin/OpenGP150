// SPDX-License-Identifier: GPL-3.0-only
// OpenGP150-FW — Clean-room i.MX RT106x IOMUXC pad mux, daisy chains & GPIO1..3 drivers.
// Pin mux/pad values, daisy inputs, and initial GPIO directions extracted from FUN_000053bc.

use crate::hal::{mmio_modify32, mmio_read32, mmio_write32, IOMUXC_BASE};

pub const GPIO1_BASE: usize = 0x401B_8000;
pub const GPIO2_BASE: usize = 0x401B_C000;
pub const GPIO3_BASE: usize = 0x401C_0000;

const IOMUXC_GPR6: usize = 0x400A_C018;
const CCM_CCGR1: usize = 0x400F_C06C;
const CCM_CCGR2: usize = 0x400F_C070;

/// Single pad entry `(mux_offset, mux_val, pad_offset, pad_val)` relative to `IOMUXC_BASE` (`0x401F_8000`).
#[unsafe(link_section = ".rodata.itcm")]
static PAD_CONFIGS: [(usize, u32, usize, u32); 67] = [
    (0x0E0, 0x15, 0x2D0, 0x0000_0000),
    (0x0E4, 0x15, 0x2D4, 0x0001_B0B0),
    (0x0E8, 0x15, 0x2D8, 0x0000_0000),
    (0x0EC, 0x12, 0x2DC, 0x0001_B0B0),
    (0x0F0, 0x12, 0x2E0, 0x0001_B0B0),
    (0x108, 0x15, 0x2F8, 0x0000_0000),
    (0x10C, 0x15, 0x2FC, 0x0000_0000),
    (0x110, 0x15, 0x300, 0x0000_0000),
    (0x114, 0x15, 0x304, 0x0001_B0B0),
    (0x118, 0x15, 0x308, 0x0000_0000),
    (0x11C, 0x15, 0x30C, 0x0000_0000),
    (0x120, 0x15, 0x310, 0x0000_0000),
    (0x124, 0x15, 0x314, 0x0000_0000),
    (0x128, 0x15, 0x318, 0x0001_B0B0),
    (0x12C, 0x15, 0x31C, 0x0001_B0B0),
    (0x130, 0x03, 0x320, 0x0000_10B0), // SAI1_MCLK / I2S MCLK
    (0x134, 0x03, 0x324, 0x0000_10B0), // SAI1_TX_BCLK
    (0x138, 0x03, 0x328, 0x0000_10B0), // SAI1_TX_SYNC
    (0x13C, 0x03, 0x32C, 0x0001_B0B0), // SAI1_TX_DATA0
    (0x140, 0x05, 0x330, 0x0001_B0B0),
    (0x144, 0x03, 0x334, 0x0001_B0B0),
    (0x148, 0x03, 0x338, 0x0001_B0B0),
    (0x14C, 0x15, 0x33C, 0x0001_B0B0),
    (0x150, 0x15, 0x340, 0x0001_B0B0),
    (0x154, 0x02, 0x344, 0x0001_B0B0), // FLEXPWM2_PWMA00 (backlight)
    (0x158, 0x05, 0x348, 0x0001_B0B0),
    (0x15C, 0x15, 0x34C, 0x0001_B0B0),
    (0x160, 0x15, 0x350, 0x0001_B0B0),
    (0x164, 0x15, 0x354, 0x0001_B0B0),
    (0x168, 0x15, 0x358, 0x0001_B0B0),
    (0x170, 0x15, 0x360, 0x0001_B0B0),
    (0x174, 0x15, 0x364, 0x0001_B0B0),
    (0x178, 0x15, 0x368, 0x0001_B0B0),
    (0x17C, 0x11, 0x36C, 0x0001_F0B0),
    (0x180, 0x11, 0x370, 0x0001_F0B0),
    (0x184, 0x11, 0x374, 0x0001_F0B0),
    (0x188, 0x11, 0x378, 0x0001_F0B0),
    (0x18C, 0x15, 0x37C, 0x0001_B0B0),
    (0x190, 0x15, 0x380, 0x0001_B0B0),
    (0x194, 0x15, 0x384, 0x0001_B0B0),
    (0x198, 0x15, 0x388, 0x0001_B0B0),
    (0x19C, 0x15, 0x38C, 0x0001_B0B0),
    (0x1A0, 0x15, 0x390, 0x0001_B0B0),
    (0x1A4, 0x15, 0x394, 0x0001_B0B0),
    (0x1A8, 0x15, 0x398, 0x0001_B0B0),
    (0x1AC, 0x11, 0x39C, 0x0001_B0B0),
    (0x1B0, 0x11, 0x3A0, 0x0001_B0B0),
    (0x1B4, 0x13, 0x3A4, 0x0001_B0B0), // LPSPI1_SCK / SDO / SDI / PCS0
    (0x1B8, 0x13, 0x3A8, 0x0001_B0B0),
    (0x1BC, 0x04, 0x3AC, 0x0001_B0B0),
    (0x1C0, 0x04, 0x3B0, 0x0001_B0B0),
    (0x1C4, 0x04, 0x3B4, 0x0001_B0B0),
    (0x1C8, 0x04, 0x3B8, 0x0001_B0B0),
    (0x1CC, 0x13, 0x3BC, 0x0001_B0B0), // LPSPI4 (display)
    (0x1D0, 0x13, 0x3C0, 0x0001_B0B0),
    (0x1D4, 0x03, 0x3C4, 0x0000_10B0),
    (0x1D8, 0x03, 0x3C8, 0x0000_10B0),
    (0x1DC, 0x15, 0x3CC, 0x0001_B0B0),
    (0x1E0, 0x15, 0x3D0, 0x0001_B0B0),
    (0x1E4, 0x15, 0x3D4, 0x0001_B0B0),
    (0x1E8, 0x15, 0x3D8, 0x0001_B0B0),
    (0x1EC, 0x11, 0x3DC, 0x0001_B0B0), // FlexSPI1 SS0_B/SCLK/DATA0..3 (ALT1 + SION)
    (0x1F0, 0x11, 0x3E0, 0x0001_B0B0),
    (0x1F4, 0x11, 0x3E4, 0x0001_B0B0),
    (0x1F8, 0x11, 0x3E8, 0x0001_B0B0),
    (0x1FC, 0x11, 0x3EC, 0x0001_B0B0),
    (0x200, 0x11, 0x3F0, 0x0001_B0B0),
];

/// IOMUXC input daisy-chain selections `(offset_from_401F_8000, value)`.
#[unsafe(link_section = ".rodata.itcm")]
static DAISY_SELECTS: [(usize, u32); 27] = [
    (0x478, 1),
    (0x4A8, 0),
    (0x4AC, 0),
    (0x4B0, 0),
    (0x4B4, 0),
    (0x4C8, 0),
    (0x4EC, 0),
    (0x4F0, 1),
    (0x4F4, 1),
    (0x4F8, 1),
    (0x51C, 0),
    (0x520, 0),
    (0x528, 0),
    (0x548, 1),
    (0x54C, 1),
    (0x598, 0),
    (0x59C, 0),
    (0x5A8, 1),
    (0x5AC, 1),
    (0x60C, 1),
    (0x610, 1),
    (0x624, 1),
    (0x628, 1),
    (0x62C, 3),
    (0x644, 1),
    (0x648, 1),
    (0x64C, 1),
];

/// Initial GPIO directions: `(port_base, pin, is_output)` matching the 36 calls in `FUN_000053bc`.
#[unsafe(link_section = ".rodata.itcm")]
static INITIAL_GPIO_PINS: [(usize, u8, bool); 36] = [
    (GPIO3_BASE, 2, false),
    (GPIO3_BASE, 3, false),
    (GPIO2_BASE, 26, false),
    (GPIO1_BASE, 11, false),
    (GPIO2_BASE, 4, true),
    (GPIO2_BASE, 22, true),
    (GPIO2_BASE, 5, true),
    (GPIO2_BASE, 13, true),
    (GPIO2_BASE, 10, true),
    (GPIO2_BASE, 15, true),
    (GPIO2_BASE, 20, true),
    (GPIO2_BASE, 23, true),
    (GPIO2_BASE, 27, true),
    (GPIO1_BASE, 22, false),
    (GPIO1_BASE, 28, true), // Audio codec reset output
    (GPIO2_BASE, 24, false), // Shift-reg MISO
    (GPIO2_BASE, 21, true),  // Shift-reg LOAD
    (GPIO2_BASE, 11, true),  // Shift-reg SCK
    (GPIO2_BASE, 25, true),  // Shift-reg MOSI
    (GPIO2_BASE, 14, true),  // Shift-reg LATCH
    (GPIO3_BASE, 4, true),   // Bit-bang I2C SCL
    (GPIO3_BASE, 5, true),   // Bit-bang I2C SDA
    (GPIO2_BASE, 9, true),   // LPSPI1 slave handshake
    (GPIO2_BASE, 8, true),   // LPSPI1 slave handshake
    (GPIO1_BASE, 10, false),
    (GPIO2_BASE, 1, true),
    (GPIO2_BASE, 7, true),   // ST7789V DC
    (GPIO1_BASE, 9, false),  // ST7789V TE input (interrupt enabled later)
    (GPIO1_BASE, 19, false),
    (GPIO1_BASE, 20, false),
    (GPIO1_BASE, 24, false),
    (GPIO1_BASE, 26, false),
    (GPIO1_BASE, 21, false),
    (GPIO1_BASE, 23, false),
    (GPIO1_BASE, 25, false),
    (GPIO1_BASE, 27, true),
];

/// Initializes GP-150 GPIO clocks, all IOMUXC pads/daisy chains, GPR6 audio/display bits, and GPIO1..3 pins.
#[unsafe(link_section = ".text.itcm")]
pub unsafe fn configure_board_pins() {
    unsafe {
        // Enable GPIO1/GPIO2/GPIO3 & IOMUXC clock gates referenced in FUN_000053bc & FUN_00010eac.
        mmio_modify32(CCM_CCGR4, |v| v | 0xC);
        mmio_modify32(CCM_CCGR2, |v| v | 0x00C0_0000 | (0x3 << 26)); // IOMUXC & GPIO3
        mmio_modify32(CCM_CCGR1, |v| v | (0x3 << 26) | (0x3 << 30)); // GPIO1 & GPIO2

        for &(mux_off, mux_val, pad_off, pad_val) in &PAD_CONFIGS {
            mmio_write32(IOMUXC_BASE + mux_off, mux_val);
            mmio_write32(IOMUXC_BASE + pad_off, pad_val);
        }
        for &(daisy_off, daisy_val) in &DAISY_SELECTS {
            mmio_write32(IOMUXC_BASE + daisy_off, daisy_val);
        }

        for &(port, pin, is_output) in &INITIAL_GPIO_PINS {
            gpio_pin_init(port, pin, is_output, false);
        }

        mmio_modify32(IOMUXC_GPR6, |v| v & 0xC3CF_FFFF);
    }
}

const CCM_CCGR4: usize = 0x400F_C078;

/// Switches `GPIO_AD_B1_12` (`0x401F_812C`) to `GPIO1[28]` output LOW prior to ES7243E I2C probing
/// (matching stock V1.1.1 `FUN_00004728` at `0x4814`), safe both at boot and on live sample-rate switches.
pub unsafe fn prepare_codec_probe_pad() {
    unsafe {
        mmio_write32(IOMUXC_BASE + 0x12C, 0x15);
        mmio_write32(IOMUXC_BASE + 0x31C, 0x0001_B0B0);
        gpio_pin_init(GPIO1_BASE, 28, true, false);
    }
}

/// Reconfigures `GPIO_AD_B1_12` (`0x401F_812C` = alt3 `SAI1_RX_DATA00`, daisy `0x594` = 1, pad `0x31C` = `0x10B0`)
/// right after codec I2C probing in `FUN_00004728`.
pub unsafe fn enable_sai_mclk_pad() {
    unsafe {
        mmio_write32(IOMUXC_BASE + 0x12C, 3);
        mmio_write32(IOMUXC_BASE + 0x594, 1);
        mmio_write32(IOMUXC_BASE + 0x31C, 0x10B0);
    }
}

/// Initializes a single GPIO pin direction and initial output level (`FUN_00010eac`), masking IMR.
#[unsafe(link_section = ".text.itcm")]
pub unsafe fn gpio_pin_init(port_base: usize, pin: u8, output: bool, initial_high: bool) {
    let bit = 1u32 << (pin & 31);
    unsafe {
        mmio_modify32(port_base + 0x14, |imr| imr & !bit); // IMR mask first
        if output {
            gpio_write_pin(port_base, pin, initial_high);
            mmio_modify32(port_base + 0x04, |gdir| gdir | bit);
        } else {
            mmio_modify32(port_base + 0x04, |gdir| gdir & !bit);
        }
        // Clear pending edge ISR flag on pin.
        mmio_write32(port_base + 0x18, bit);
    }
}

/// Sets or clears one GPIO output pin (`GPIO_DR` at `+0x00`).
#[inline(always)]
#[unsafe(link_section = ".text.itcm")]
pub unsafe fn gpio_write_pin(port_base: usize, pin: u8, high: bool) {
    let bit = 1u32 << (pin & 31);
    unsafe {
        if high {
            mmio_modify32(port_base, |dr| dr | bit);
        } else {
            mmio_modify32(port_base, |dr| dr & !bit);
        }
    }
}

/// Configures GPIO pin output direction dynamically (used by open-drain bit-bang I2C SDA).
#[inline(always)]
#[unsafe(link_section = ".text.itcm")]
pub unsafe fn gpio_set_output(port_base: usize, pin: u8, is_output: bool) {
    let bit = 1u32 << (pin & 31);
    unsafe {
        if is_output {
            mmio_modify32(port_base + 0x04, |gdir| gdir | bit);
        } else {
            mmio_modify32(port_base + 0x04, |gdir| gdir & !bit);
        }
    }
}

/// Reads current sampled pad level from `GPIO_PSR` (`+0x08`).
#[inline(always)]
#[unsafe(link_section = ".text.itcm")]
pub unsafe fn gpio_read_pin(port_base: usize, pin: u8) -> bool {
    unsafe { ((mmio_read32(port_base + 0x08) >> (pin & 31)) & 1) != 0 }
}

/// Sets GPIO interrupt edge mode (`ICR1/2`) and unmasks `IMR` (`+0x14`).
pub unsafe fn gpio_enable_rising_irq(port_base: usize, pin: u8) {
    let bit = 1u32 << (pin & 31);
    let icr_off = if pin < 16 { 0x0C } else { 0x10 };
    let shift = ((pin & 15) * 2) as u32;
    unsafe {
        mmio_modify32(port_base + icr_off, |icr| (icr & !(0x3 << shift)) | (0x2 << shift));
        mmio_write32(port_base + 0x18, bit);
        mmio_modify32(port_base + 0x14, |imr| imr | bit);
    }
}
