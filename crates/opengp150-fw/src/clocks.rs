// SPDX-License-Identifier: GPL-3.0-only
// OpenGP150-FW — Clean-room i.MX RT106x clocks, PLLs, DCDC/PMU, XBARA1, PIT/GPT & SNVS reboot.
// Derived from GP-150 bare-metal startup (600 MHz ARM, 48 kHz/44.1 kHz Audio PLL4, USB1/ENET/SYS PLLs).

use core::sync::atomic::{AtomicBool, AtomicI8, AtomicU32, Ordering};

use crate::hal::{
    dsb, isb, mmio_modify32, mmio_read16, mmio_read32, mmio_write16, mmio_write32, nvic_enable_irq,
    spin_wait_mask32, Reg32, CCM_ANALOG_BASE, CCM_ANALOG_PLL_AUDIO, CCM_ANALOG_PLL_AUDIO_DENOM,
    CCM_ANALOG_PLL_AUDIO_NUM, CCM_BASE, MPU_CTRL, SCB_AIRCR, SCB_CCR, SCB_CCSIDR, SCB_CSSELR,
    SCB_ICIALLU, SCB_SHCSR, WDOG1_WCR, WDOG1_WMCR,
};

static CURRENT_CPU_HZ: AtomicU32 = AtomicU32::new(600_000_000);
static DISPLAY_BUDGET_CYCLES: AtomicU32 = AtomicU32::new(960_000);
static CLOCK_STEP_EVENT: AtomicBool = AtomicBool::new(false);
static CURRENT_IPG_HZ: AtomicU32 = AtomicU32::new(150_000_000);
static TEMPMON_ROOM_CNT: AtomicU32 = AtomicU32::new(1600);
static TEMPMON_HOT_CNT: AtomicU32 = AtomicU32::new(1150);
static TEMPMON_HOT_TEMP: AtomicU32 = AtomicU32::new(105);
static LAST_DIE_TEMP_C: AtomicI8 = AtomicI8::new(35);

// DCDC & XTALOSC24M / PMU / TEMPMON / OCOTP registers
const DCDC_REG0_ADDR: usize = 0x4008_0000;
pub const DCDC_REG3: Reg32<0x4008_000C> = Reg32;
const TEMPMON_TEMPSENSE0: usize = CCM_ANALOG_BASE + 0x180;
const TEMPMON_TEMPSENSE0_SET: usize = CCM_ANALOG_BASE + 0x184;
const TEMPMON_TEMPSENSE0_CLR: usize = CCM_ANALOG_BASE + 0x188;
const TEMPMON_TEMPSENSE1: usize = CCM_ANALOG_BASE + 0x190;
const OCOTP_ANA1: usize = 0x401F_44E0;

const CCM_ANALOG_PLL_ARM: usize = CCM_ANALOG_BASE + 0x00;
const CCM_ANALOG_PLL_USB1: usize = CCM_ANALOG_BASE + 0x10;
const CCM_ANALOG_PLL_AUDIO_CLR: usize = CCM_ANALOG_BASE + 0x78;
const CCM_ANALOG_PLL_ENET: usize = CCM_ANALOG_BASE + 0xE0;
const CCM_ANALOG_PLL_ENET_SET: usize = CCM_ANALOG_BASE + 0xE4;
const CCM_ANALOG_PFD_480: usize = CCM_ANALOG_BASE + 0xF0;
const CCM_ANALOG_PFD_528: usize = CCM_ANALOG_BASE + 0x100;
const CCM_ANALOG_MISC0: usize = CCM_ANALOG_BASE + 0x150;
const CCM_ANALOG_MISC0_SET: usize = CCM_ANALOG_BASE + 0x154;
const CCM_ANALOG_MISC0_CLR: usize = CCM_ANALOG_BASE + 0x158;
const CCM_ANALOG_MISC1: usize = CCM_ANALOG_BASE + 0x160;
const CCM_ANALOG_MISC2: usize = CCM_ANALOG_BASE + 0x170;
const XTALOSC24M_LOWPWR_CTRL: usize = CCM_ANALOG_BASE + 0x270;
const XTALOSC24M_LOWPWR_CTRL_CLR: usize = CCM_ANALOG_BASE + 0x278;
const PMU_BIAS_TRIM: usize = CCM_ANALOG_BASE + 0x2C0;

// CCM clock control registers
const CCM_CCR: usize = CCM_BASE + 0x00;
const CCM_CACRR: usize = CCM_BASE + 0x10;
const CCM_CBCDR: usize = CCM_BASE + 0x14;
const CCM_CBCMR: usize = CCM_BASE + 0x18;
const CCM_CDHIPR: usize = CCM_BASE + 0x48;
const CCM_CLPCR: usize = CCM_BASE + 0x54;
const CCM_CGPR: usize = CCM_BASE + 0x60;
const CCM_CCGR0: usize = CCM_BASE + 0x68;
const CCM_CCGR1: usize = CCM_BASE + 0x6C;
const CCM_CCGR2: usize = CCM_BASE + 0x70;
const CCM_CCGR3: usize = CCM_BASE + 0x74;
const CCM_CCGR4: usize = CCM_BASE + 0x78;
const CCM_CCGR5: usize = CCM_BASE + 0x7C;
const CCM_CCGR6: usize = CCM_BASE + 0x80;
const CCM_CMEOR: usize = CCM_BASE + 0x84;

// IOMUXC GPR registers configured during clock init
const IOMUXC_GPR1: usize = 0x400A_C004;
const IOMUXC_GPR2: usize = 0x400A_C008;
const IOMUXC_GPR5: usize = 0x400A_C014;

// XBARA1 crossbar
pub const XBARA1_BASE: usize = 0x403B_C000;

// PIT timer
pub const PIT_BASE: usize = 0x4008_4000;
const PIT_IRQ: u8 = 122;

// GPT1
pub const GPT1_BASE: usize = 0x401E_C000;

// SNVS GPR0, SNVS GPR1, SNVS_LPGPR & Cache clean+invalidate
pub const IOMUXC_SNVS_GPR0: Reg32<0x400A_4000> = Reg32;
pub const IOMUXC_SNVS_GPR1: Reg32<0x400A_4004> = Reg32;
pub const SNVS_LPGPR: Reg32<0x400D_4068> = Reg32;
const NVIC_ICER_BASE: usize = 0xE000_E180;
const SCB_DCCISW: usize = 0xE000_EF74;

/// Packed `(ccm_descriptor, value)` table reproducing GP-150 clock mux/divider setup (`FUN_00004aec`).
/// Encoding matches i.MX RT106x clock SDK: `[7:0]` register offset from `CCM_BASE`,
/// `[12:8]` bit shift, `[25:13]` mask, `[31:26]` `CCM_CDHIPR` busy bit (`0x20` = no wait).
#[unsafe(link_section = ".rodata.itcm")]
static PRE_PLL_CCM_STEPS: [(u32, u32); 2] = [
    (0x8000_6C18, 1), // CSCMR1[PERCLK_PODF]
    (0x1400_3914, 1), // CBCDR[AHB_PODF]
];

#[unsafe(link_section = ".rodata.itcm")]
static POST_DCDC_CCM_STEPS: [(u32, u32); 42] = [
    (0x0400_EA14, 0), // CBCDR[PERIPH_CLK2_SEL] = pll3_sw_clk
    (0x8000_6814, 3), // CBCDR[IPG_PODF] = /4 (150 MHz)
    (0x4000_E010, 1), // CACRR[ARM_PODF] = /2 (600 MHz from 1200 MHz PLL1)
    (0x8000_FB14, 0), // CBCDR[PERIPH_CLK_SEL] = pre_periph_clk_sel
    (0x8007_E01C, 0), // CSCMR2[CAN_CLK_SEL] = 0
    (0x8000_EB24, 1), // CSCDR1[UART_CLK_SEL] = osc_clk (24 MHz)
    (0x8000_301C, 0), // CSCMR2[UART_CLK_PODF] = /1
    (0x8000_F024, 1), // USDHC1/UART mux/div steps from FUN_00004aec
    (0x8000_311C, 0),
    (0x8000_F71C, 3),
    (0x8000_7D1C, 1),
    (0x8000_FD18, 3), // CSCMR1[FLEXSPI_CLK_SEL]
    (0x8000_6818, 3), // CSCMR1[FLEXSPI_PODF]
    (0x8000_FA18, 3), // CSCMR1[LPSPI_CLK_SEL] = PLL3 PFD0
    (0x8000_6418, 2), // CSCMR1[LPSPI_PODF] = /3
    (0x8000_7924, 3), // CSCDR1[TRACE_PODF]
    (0x8000_6E18, 0),
    (0x8000_E628, 7), // CS1CDR[SAI1_CLK_PRED] = /8 (PLL4 786.432M / 4 / 8 = 24.576 MHz MCLK)
    (0x8007_E028, 0), // CS1CDR[SAI1_CLK_PODF] = /1
    (0x8000_6A1C, 2), // CSCMR2[SAI1_CLK_SEL] = PLL_AUDIO (pll4)
    (0x8000_E62C, 2), // CS2CDR[SAI2_CLK_SEL]
    (0x8007_E02C, 0),
    (0x8000_6C1C, 2),
    (0x8000_F628, 2), // CS1CDR[SAI3_CLK_SEL]
    (0x8007_F028, 0),
    (0x8000_6E1C, 2),
    (0x8007_F338, 0), // CSCDR2[LPI2C_CLK_SEL]
    (0x8000_3238, 0), // CSCDR2[LPI2C_CLK_PODF]
    (0x8007_E220, 1), // CSCDR3[CSI_CLK_SEL]
    (0x8000_6820, 2), // CSCDR3[CSI_PODF]
    (0x8007_E024, 0), // CSCDR1[USDHC1/2]
    (0x8000_2624, 0),
    (0x8000_F930, 1), // CDCDR[SPDIF0_CLK_SEL]
    (0x8000_F630, 7),
    (0x8000_7430, 3),
    (0x8000_EC30, 1),
    (0x8000_E930, 7),
    (0x8000_6730, 3),
    (0x8000_E928, 1),
    (0x8000_F928, 7),
    (0x8000_7320, 3),
    (0x8000_200C, 0), // CBCDR/CACRR cleanup
];

#[unsafe(link_section = ".rodata.itcm")]
static POST_PLL_CCM_STEPS: [(u32, u32); 4] = [
    (0x8000_7218, 3), // CSCMR1[PERCLK_PODF / TRACE]
    (0x1400_3914, 0), // CBCDR[AHB_PODF] = /1 (600 MHz AHB/Core)
    (0x8000_6C18, 0), // CSCMR1[PERCLK_PODF] = /1
    (0x8000_261C, 1),
];

/// Clock-gate pre-mask clears applied before configuring individual peripheral muxes.
#[unsafe(link_section = ".rodata.itcm")]
static CCM_CCGR_PRE_MASKS: [(usize, u32); 24] = [
    (CCM_CCGR1, 0xFFFC_FCFF),
    (CCM_CCGR2, 0xFC3F_3FFF),
    (CCM_CCGR0, 0xF0FF_FFFF),
    (CCM_CCGR1, 0xFF0F_CFFF),
    (CCM_CCGR6, 0xFFFF_FFF3),
    (CCM_CCGR6, 0xFFFF_FFCF),
    (CCM_CCGR6, 0xFFFF_F3FF),
    (CCM_CMEOR, 0xFFFF_FFF3),
    (CCM_CCGR1, 0xFFFF_FF00),
    (CCM_CCGR0, 0xFF3F_FFFF),
    (CCM_CCGR5, 0xFFF3_FFFF),
    (CCM_CCGR5, 0xFFCF_FFFF),
    (CCM_CCGR5, 0xFF3F_FFFF),
    (CCM_CCGR2, 0xFFFF_F03F),
    (CCM_CCGR0, 0xFFC0_3FFF),
    (CCM_CMEOR, 0xFFFF_FC3F),
    (CCM_CCGR0, 0xCFFF_CFFF),
    (CCM_CCGR1, 0xFCFF_FFFF),
    (CCM_CCGR3, 0xFFFF_FF33),
    (CCM_CCGR5, 0xF0FF_FFFF),
    (CCM_CCGR6, 0xFFFF_3FFF),
    (CCM_CCGR5, 0xFFFF_3FFF),
    (CCM_CCGR5, 0xFFFF_FFF3),
    (CCM_CCGR3, 0xFFFF_FFFC),
];

/// Writes a single SDK-encoded CCM bitfield and waits for the corresponding `CCM_CDHIPR` handshake bit.
#[unsafe(link_section = ".text.itcm")]
unsafe fn ccm_set_field(encoded: u32, val: u32) {
    let shift = (encoded & 0x1FFF) >> 8;
    let mask = (encoded & 0x03FF_FFFF) >> 13;
    let reg = CCM_BASE + (encoded as usize & 0xFF);
    let busy_bit = encoded >> 26;
    unsafe {
        mmio_modify32(reg, |v| (v & !(mask << shift)) | ((val & mask) << shift));
        if busy_bit < 32 {
            spin_wait_mask32(CCM_CDHIPR, 1 << busy_bit, false, 100_000);
        }
    }
}

#[unsafe(link_section = ".text.itcm")]
unsafe fn set_pfd(reg: usize, pfd: u32, frac: u32) {
    let shift = (pfd << 3) & 0xFF;
    let target = frac & 0x3F;
    unsafe {
        let cur = mmio_read32(reg);
        if ((cur >> shift) & 0xBF) == target {
            return;
        }
        let clkgate = 1u32 << (shift + 7);
        mmio_write32(reg, cur | clkgate);
        dsb();
        let updated = (mmio_read32(reg) & !(0xBF << shift)) | clkgate | (target << shift);
        mmio_write32(reg, updated);
        dsb();
        mmio_write32(reg, updated & !clkgate);
        dsb();
        isb();
        for _ in 0..512u32 {
            core::hint::spin_loop();
        }
    }
}

/// Initializes i.MX RT106x DCDC, XTAL24M, ARM/SYS/USB1/AUDIO/ENET PLLs, PFDs, CCM dividers & CCGR0..6.
#[unsafe(link_section = ".text.itcm")]
pub unsafe fn configure_clocks() {
    unsafe {
        // PMU bias & XTAL24M switch (`FUN_00004aec` -> `FUN_000076a0`, `FUN_000076dc`, `FUN_00007838`)
        mmio_modify32(PMU_BIAS_TRIM, |v| (v & !0x2_0000) | 0x1_0000);
        spin_wait_mask32(XTALOSC24M_LOWPWR_CTRL, 0x1_0000, true, 100_000);
        mmio_write32(CCM_ANALOG_MISC0_SET, 0x1_0000);
        spin_wait_mask32(CCM_ANALOG_MISC0, 0x8000, true, 100_000);
        mmio_write32(CCM_ANALOG_MISC0_CLR, 0x1_0000);

        mmio_modify32(XTALOSC24M_LOWPWR_CTRL, |v| v | 1);
        mmio_write32(XTALOSC24M_LOWPWR_CTRL_CLR, 0x10);

        // CCM_CCR[OSCNT] = 0x7F
        mmio_modify32(CCM_CCR, |v| (v & !0xFF) | 0x7F);
        for &(enc, val) in &PRE_PLL_CCM_STEPS {
            ccm_set_field(enc, val);
        }

        // Raise DCDC VDD_SOC target to 1.275 V (0x13) and wait for DCDC_STS_DC_OK.
        DCDC_REG3.modify(|v| (v & !0x1F) | 0x13);
        spin_wait_mask32(DCDC_REG0_ADDR, 0x8000_0000, true, 200_000);

        for &(reg, mask) in &CCM_CCGR_PRE_MASKS {
            mmio_modify32(reg, |v| v & mask);
        }
        for &(enc, val) in &POST_DCDC_CCM_STEPS {
            ccm_set_field(enc, val);
        }

        // ARM PLL1 = 24 MHz * 100 / 2 = 1200 MHz (`DIV_SELECT=100`, `ENABLE=1`, `POWERDOWN=0`).
        // Bypass to 24 MHz reference before reprogramming, lock, then clear BYPASS (FUN_000075e4).
        mmio_modify32(CCM_ANALOG_PLL_ARM, |v| (v & 0xFFFF_3FFF) | 0x1_0000);
        mmio_modify32(CCM_ANALOG_PLL_ARM, |v| (v & 0xFFFF_EF80) | 100 | 0x2000);
        spin_wait_mask32(CCM_ANALOG_PLL_ARM, 0x8000_0000, true, 200_000);
        mmio_modify32(CCM_ANALOG_PLL_ARM, |v| v & !0x1_0000);

        // SYS PLL2 PFD2 = 29 (`0x1D` => 528 * 18 / 29 = 327.72 MHz, /2 = 163.86 MHz <= 166 MHz SEMC spec).
        // Note: on i.MX RT1062, IPG_PODF max is /4 (2-bit field); at 720/792/864 MHz CPU clocks with AHB=/1,
        // IPG_CLK_ROOT runs at 180/198/216 MHz (hardware max divider limit above 600 MHz).
        set_pfd(CCM_ANALOG_PFD_528, 2, 0x1D);
        mmio_modify32(CCM_ANALOG_PLL_USB1, |v| (v & 0xFFFF_3FFF) | 0x1_0000);
        mmio_modify32(CCM_ANALOG_PLL_USB1, |v| (v & 0xFFFF_FFFD) | 0x3040);
        spin_wait_mask32(CCM_ANALOG_PLL_USB1, 0x8000_0000, true, 200_000);
        mmio_modify32(CCM_ANALOG_PLL_USB1, |v| v & !0x1_0000);

        // USB1 PFD0..3 (`0x0E`, `0x10`, `0x11`, `0x13`), then clear EN_USB_CLKS until USB PHY init.
        set_pfd(CCM_ANALOG_PFD_480, 0, 0x0E);
        set_pfd(CCM_ANALOG_PFD_480, 1, 0x10);
        set_pfd(CCM_ANALOG_PFD_480, 2, 0x11);
        set_pfd(CCM_ANALOG_PFD_480, 3, 0x13);
        mmio_modify32(CCM_ANALOG_PLL_USB1, |v| v & !0x40);

        // Audio PLL4 startup (`48 kHz` fractional base `NUM=1, DENOM=960000, DIV_SELECT=28`),
        // subsequently tuned live for 44.1 / 48 kHz by `set_audio_pll_rate`.
        CCM_ANALOG_PLL_AUDIO.modify(|v| v & !0x2000);
        CCM_ANALOG_PLL_AUDIO.modify(|v| (v & 0xFFFF_3FFF) | 0x1_0000);
        CCM_ANALOG_PLL_AUDIO_NUM.write(1);
        CCM_ANALOG_PLL_AUDIO_DENOM.write(960_000);
        mmio_modify32(CCM_ANALOG_MISC2, |v| v & 0xFF7F_7FFF);
        CCM_ANALOG_PLL_AUDIO.modify(|v| (v & 0xFFFF_EF80) | 0x201C);
        spin_wait_mask32(CCM_ANALOG_PLL_AUDIO_BASE(), 0x8000_0000, true, 200_000);
        mmio_write32(CCM_ANALOG_PLL_AUDIO_CLR, 0x1_0000);

        // Bypass / power down Video PLL (`0x400D_80A0`, `FUN_00006f34`) & clear MISC2 post-dividers.
        mmio_write32(CCM_ANALOG_BASE + 0xA0, 0x1000);
        mmio_modify32(CCM_ANALOG_BASE + 0xA0, |v| v | 0x1_0000);
        mmio_modify32(CCM_ANALOG_MISC2, |v| v & 0x3FFF_FFFF);
        mmio_modify32(CCM_ANALOG_BASE + 0xA0, |v| v | 0x2000);

        // ENET PLL (`0x400D_80E0`): bypass, configure, lock, un-bypass, then set bypass (`FUN_00007624`).
        mmio_modify32(CCM_ANALOG_PLL_ENET, |v| (v & 0xFFFF_3FFF) | 0x1_0000);
        mmio_modify32(CCM_ANALOG_PLL_ENET, |v| (v & 0xFFFF_EFF0) | (1 << 13) | 1);
        spin_wait_mask32(CCM_ANALOG_PLL_ENET, 0x8000_0000, true, 200_000);
        mmio_modify32(CCM_ANALOG_PLL_ENET, |v| v & !0x1_0000);
        mmio_write32(CCM_ANALOG_PLL_ENET_SET, 0x1_0000);

        for &(enc, val) in &POST_PLL_CCM_STEPS {
            ccm_set_field(enc, val);
        }

        // Clear PMU low-bits & configure CCM_CGPR + IOMUXC_GPR1/2/5.
        // Keep SAI1_MCLK_DIR (bit 19) = 0 (INPUT, matching stock V1.1.1 0x507a..0x50be) so RT1062
        // never drives against the external 24.576 MHz crystal oscillator X2 (`EAS 24.576`).
        mmio_modify32(CCM_ANALOG_MISC1, |v| v & !0x1F);
        mmio_modify32(CCM_CGPR, |v| (v & 0xFE00_FE00) | 0x0012_0001);
        mmio_modify32(IOMUXC_GPR2, |v| v & 0xFB00_FFFF);
        mmio_modify32(IOMUXC_GPR1, |v| v & 0xFFF1_F000);
        mmio_modify32(IOMUXC_GPR5, |v| v & 0xCFFF_FFFF);

        // Un-gate all CCGR0..6 peripheral clocks + CMEOR before peripheral init.
        for reg in [
            CCM_CCGR0, CCM_CCGR1, CCM_CCGR2, CCM_CCGR3, CCM_CCGR4, CCM_CCGR5, CCM_CCGR6,
            CCM_CMEOR,
        ] {
            mmio_write32(reg, 0xFFFF_FFFF);
        }
        CURRENT_CPU_HZ.store(600_000_000, Ordering::Release);
        CURRENT_IPG_HZ.store(150_000_000, Ordering::Release);
    }
}

#[inline(always)]
pub fn current_cpu_hz() -> u32 {
    CURRENT_CPU_HZ.load(Ordering::Relaxed)
}

#[inline(always)]
pub fn current_cpu_mhz() -> u16 {
    (current_cpu_hz() / 1_000_000) as u16
}

#[inline(always)]
pub fn current_ipg_hz() -> u32 {
    CURRENT_IPG_HZ.load(Ordering::Relaxed)
}

#[inline(always)]
pub fn current_block_budget_cycles() -> u32 {
    ((current_cpu_hz() as u64 * opengp150_core::AUDIO_BLOCK_SAMPLES as u64)
        / opengp150_core::SAMPLE_RATE as u64) as u32
}

#[inline(always)]
pub fn current_display_budget_cycles() -> u32 {
    DISPLAY_BUDGET_CYCLES.load(Ordering::Relaxed)
}

#[inline(always)]
pub fn take_clock_step_event() -> bool {
    CLOCK_STEP_EVENT.swap(false, Ordering::AcqRel)
}

/// Updates the steady-state display budget denominator from the selected `cpu_mode` ceiling
/// (`528/600/720/792/864 MHz`) so background DVFS frequency scaling never makes DSP % jump backwards.
pub fn set_display_budget_for_mode(cpu_mode: u8, thermal_cap_mhz: u16) -> u32 {
    let ceil_mhz = match cpu_mode {
        1 => 528u16,
        2 => 600u16,
        3 => 720u16,
        4 => 792u16,
        5 => 864u16,
        _ => 792u16, // AUTO mode scales seamlessly across 528..=792 MHz
    };
    let mut eff_mhz = ceil_mhz.min(thermal_cap_mhz).clamp(528, 864);
    if eff_mhz > 600 && (unsafe { mmio_read32(CCM_CBCDR) } & (1 << 6)) == 0 {
        eff_mhz = 600;
    }
    let budget = (((eff_mhz as u64 * 1_000_000) * opengp150_core::AUDIO_BLOCK_SAMPLES as u64)
        / opengp150_core::SAMPLE_RATE as u64) as u32;
    DISPLAY_BUDGET_CYCLES.store(budget.max(1), Ordering::Release);
    budget.max(1)
}

/// Ramps `DCDC_REG3` up (`up == true`) or down (`up == false`) outside critical IRQ-off sections
/// so `with_irq_off(|| set_arm_clock_fast(target))` never blocks audio/USB interrupts for >1 ms.
#[unsafe(link_section = ".text.itcm")]
#[inline(never)]
pub unsafe fn ramp_dcdc_for_mhz(target_mhz: u16, up: bool) {
    let mut cfg = opengp150_core::opp_config_for_mhz(target_mhz);
    unsafe {
        if cfg.0 > 600 && (mmio_read32(CCM_CBCDR) & (1 << 6)) == 0 {
            cfg = opengp150_core::opp_config_for_mhz(600);
        }
        let dcdc_trg = cfg.4;
        let orig_trg = DCDC_REG3.read() & 0x1F;
        let mut cur_trg = orig_trg;
        if up {
            while dcdc_trg > cur_trg {
                cur_trg = (cur_trg + 1).min(dcdc_trg);
                DCDC_REG3.modify(|v| (v & !0x1F) | cur_trg);
                dsb();
                for _ in 0..80_000u32 {
                    core::hint::spin_loop();
                }
                spin_wait_mask32(DCDC_REG0_ADDR, 0x8000_0000, true, 200_000);
            }
            if dcdc_trg > orig_trg {
                for _ in 0..200_000u32 {
                    core::hint::spin_loop();
                }
            }
        } else {
            while dcdc_trg < cur_trg {
                cur_trg = cur_trg.saturating_sub(2).max(dcdc_trg);
                DCDC_REG3.modify(|v| (v & !0x1F) | cur_trg);
                dsb();
                for _ in 0..4_000u32 {
                    core::hint::spin_loop();
                }
                spin_wait_mask32(DCDC_REG0_ADDR, 0x8000_0000, true, 200_000);
            }
        }
    }
}

/// Switches Cortex-M7F ARM clock glitch-free between verified OPPs (`528, 600, 720, 792, 864 MHz`),
/// adjusting `DCDC_REG3` core voltage safely (raise before speeding up, lower after slowing down).
/// Must run in ITCM with IRQs disabled.
#[allow(dead_code)]
#[unsafe(link_section = ".text.itcm")]
#[inline(never)]
pub unsafe fn set_arm_clock(target_mhz: u16) -> u32 {
    unsafe { set_arm_clock_core(target_mhz, true) }
}

/// Switches Cortex-M7F ARM clock quickly after `ramp_dcdc_for_mhz(target, true)` has already raised
/// `DCDC_REG3`, deferring any `DCDC_REG3` step-down to `ramp_dcdc_for_mhz(target, false)`.
#[unsafe(link_section = ".text.itcm")]
#[inline(never)]
pub unsafe fn set_arm_clock_fast(target_mhz: u16) -> u32 {
    unsafe { set_arm_clock_core(target_mhz, false) }
}

#[unsafe(link_section = ".text.itcm")]
#[inline(never)]
unsafe fn set_arm_clock_core(target_mhz: u16, lower_dcdc_now: bool) -> u32 {
    let (mut mhz, mut div_sel, mut arm_podf, mut ipg_podf, mut dcdc_trg) =
        opengp150_core::opp_config_for_mhz(target_mhz);

    unsafe {
        // Safety guard: only exceed 600 MHz when SEMC SDRAM runs from its independent clock (`PLL2_PFD2`).
        if mhz > 600 && (mmio_read32(CCM_CBCDR) & (1 << 6)) == 0 {
            let cfg = opengp150_core::opp_config_for_mhz(600);
            mhz = cfg.0;
            div_sel = cfg.1;
            arm_podf = cfg.2;
            ipg_podf = cfg.3;
            dcdc_trg = cfg.4;
        }
        let cur_mhz = current_cpu_mhz();
        if mhz == cur_mhz {
            return current_cpu_hz();
        }

        let orig_trg = DCDC_REG3.read() & 0x1F;
        let mut cur_trg = orig_trg;
        while dcdc_trg > cur_trg {
            cur_trg = (cur_trg + 1).min(dcdc_trg);
            DCDC_REG3.modify(|v| (v & !0x1F) | cur_trg);
            dsb();
            for _ in 0..80_000u32 {
                core::hint::spin_loop();
            }
            spin_wait_mask32(DCDC_REG0_ADDR, 0x8000_0000, true, 200_000);
        }
        if dcdc_trg > orig_trg {
            for _ in 0..200_000u32 {
                core::hint::spin_loop();
            }
        }

        // Temporarily switch periph_clk to PERIPH_CLK2 (`PLL3_SW_CLK` 480 MHz / 1) before altering PLL1.
        mmio_modify32(CCM_CBCMR, |v| v & !(0x3 << 12));
        mmio_modify32(CCM_CBCDR, |v| v & !(0x7 << 27));
        spin_wait_mask32(CCM_CDHIPR, 1 << 3, false, 100_000);
        mmio_modify32(CCM_CBCDR, |v| v | (1 << 25));
        spin_wait_mask32(CCM_CDHIPR, 1 << 5, false, 100_000);

        // Bypass PLL1, reprogram DIV_SELECT, update ARM_PODF & IPG_PODF, wait LOCK, unbypass.
        mmio_modify32(CCM_ANALOG_PLL_ARM, |v| (v & 0xFFFF_3FFF) | 0x1_0000);
        mmio_modify32(CCM_ANALOG_PLL_ARM, |v| (v & 0xFFFF_EF80) | div_sel | 0x2000);
        spin_wait_mask32(CCM_ANALOG_PLL_ARM, 0x8000_0000, true, 200_000);

        mmio_modify32(CCM_CACRR, |v| (v & !0x7) | (arm_podf & 0x7));
        spin_wait_mask32(CCM_CDHIPR, 1 << 16, false, 100_000);
        mmio_modify32(CCM_CBCDR, |v| (v & !(0x3 << 8)) | ((ipg_podf & 0x3) << 8));
        dsb();

        mmio_modify32(CCM_ANALOG_PLL_ARM, |v| v & !0x1_0000);
        mmio_modify32(CCM_CBCDR, |v| v & !(1 << 25));
        spin_wait_mask32(CCM_CDHIPR, 1 << 5, false, 100_000);
        SCB_ICIALLU.write(0);
        dsb();
        isb();

        if lower_dcdc_now {
            while dcdc_trg < cur_trg {
                cur_trg = cur_trg.saturating_sub(2).max(dcdc_trg);
                DCDC_REG3.modify(|v| (v & !0x1F) | cur_trg);
                dsb();
                for _ in 0..4_000u32 {
                    core::hint::spin_loop();
                }
                spin_wait_mask32(DCDC_REG0_ADDR, 0x8000_0000, true, 200_000);
            }
        }

        let new_cpu_hz = (mhz as u32) * 1_000_000;
        let new_ipg_hz = new_cpu_hz / (ipg_podf + 1);
        CURRENT_CPU_HZ.store(new_cpu_hz, Ordering::Release);
        CURRENT_IPG_HZ.store(new_ipg_hz, Ordering::Release);
        CLOCK_STEP_EVENT.store(true, Ordering::Release);
        // Keep GPT1 free-running microsecond prescaler calibrated if enabled.
        if (mmio_read32(GPT1_BASE) & 1) != 0 {
            mmio_write32(GPT1_BASE + 0x04, (new_ipg_hz / 1_000_000).saturating_sub(1));
        }
        dsb();
        isb();
        new_cpu_hz
    }
}

/// Configures `CCM_CLPCR` (`LPM = 00b`) so `WFI` gates the Cortex-M7 core clock during idle
/// while keeping eDMA, SAI1, USB1, PIT, LPSPI, LPUART, and SEMC SDRAM running uninterrupted.
pub unsafe fn configure_wfi_run_mode() {
    unsafe {
        mmio_modify32(CCM_CLPCR, |v| v & !0x3);
        dsb();
    }
}

/// Gates confirmed-unused RT1062 peripherals (`CAN1/2`, `ENET`, `LPSPI2/3`, `SAI2/3`, `GPT2`,
/// `LPUART2/3`, `USDHC1/2`, `DCP`, `MQS`) to cut idle power without disturbing audio/USB/UI/SDRAM.
#[unsafe(link_section = ".text.itcm")]
pub unsafe fn gate_unused_peripherals() {
    unsafe {
        // CCGR0: gate MQS(CG2), DCP(CG5), LPUART3(CG6), CAN1/1S/2/2S(CG7..10), GPT2/2S(CG12..13), LPUART2(CG14).
        // Keep AIPS_TZ1(CG0), AIPS_TZ2(CG1), FLEXSPI2/EXSC(CG3), SIM_M_MAIN(CG4), TRACE(CG11), GPIO2(CG15) ON.
        const CCGR0_GATE_MASK: u32 = (0x3 << 4)
            | (0x3 << 10)
            | (0x3 << 12)
            | (0x3 << 14)
            | (0x3 << 16)
            | (0x3 << 18)
            | (0x3 << 20)
            | (0x3 << 24)
            | (0x3 << 26)
            | (0x3 << 28);
        mmio_modify32(CCM_CCGR0, |v| v & !CCGR0_GATE_MASK);
        // CCGR1: gate LPSPI2(CG1), LPSPI3(CG2), ENET(CG5). Keep LPSPI1(CG0), LPSPI4(CG3), PIT(CG6), ADC2(CG7), ADC1(CG8), GPT1(CG10..11), GPIO1(CG13).
        mmio_modify32(CCM_CCGR1, |v| v & !((0x3 << 2) | (0x3 << 4) | (0x3 << 10)));
        // CCGR5: gate SAI2(CG10) and SAI3(CG11). Keep DMA(CG3), SIM_MAIN(CG8), SAI1(CG9), LPUART1(CG12).
        mmio_modify32(CCM_CCGR5, |v| v & !((0x3 << 20) | (0x3 << 22)));
        // CCGR6: gate USDHC1(CG1) and USDHC2(CG2). Keep USBOH3(CG0), DCDC(CG3), FLEXSPI(CG5).
        mmio_modify32(CCM_CCGR6, |v| v & !((0x3 << 2) | (0x3 << 4)));
        dsb();
        isb();
    }
}

/// Reads factory calibration from `OCOTP_ANA1` (`0x401F_44E0`) and starts periodic ~0.5 s `TEMPMON` sampling.
pub unsafe fn tempmon_init() {
    unsafe {
        let ana1 = mmio_read32(OCOTP_ANA1);
        let room_cnt = (ana1 >> 20) & 0xFFF;
        let hot_cnt = (ana1 >> 8) & 0xFFF;
        let hot_temp = ana1 & 0xFF;
        if room_cnt > hot_cnt + 20 && hot_temp >= 50 && hot_temp <= 135 {
            TEMPMON_ROOM_CNT.store(room_cnt, Ordering::Release);
            TEMPMON_HOT_CNT.store(hot_cnt, Ordering::Release);
            TEMPMON_HOT_TEMP.store(hot_temp, Ordering::Release);
        }
        mmio_write32(TEMPMON_TEMPSENSE0_CLR, 1); // Clear POWER_DOWN
        mmio_write32(TEMPMON_TEMPSENSE1, 0x4000); // ~0.5 s period at 32.768 kHz
        mmio_write32(TEMPMON_TEMPSENSE0_SET, 1 << 1); // MEASURE_TEMP
    }
}

/// Returns the most recent calibrated Cortex-M7F die temperature in degrees Celsius (`-20..=125`).
pub unsafe fn tempmon_read_celsius() -> i8 {
    let raw = unsafe { mmio_read32(TEMPMON_TEMPSENSE0) };
    if (raw & (1 << 2)) != 0 {
        let temp_cnt = ((raw >> 8) & 0xFFF) as i32;
        let room_cnt = TEMPMON_ROOM_CNT.load(Ordering::Relaxed) as i32;
        let hot_cnt = TEMPMON_HOT_CNT.load(Ordering::Relaxed) as i32;
        let hot_temp = TEMPMON_HOT_TEMP.load(Ordering::Relaxed) as i32;
        let denom = (room_cnt - hot_cnt).max(1);
        let deg_c = (hot_temp - ((temp_cnt - hot_cnt) * (hot_temp - 25)) / denom).clamp(-20, 125) as i8;
        LAST_DIE_TEMP_C.store(deg_c, Ordering::Release);
        return deg_c;
    }
    LAST_DIE_TEMP_C.load(Ordering::Relaxed)
}

#[inline(always)]
const fn ccm_analog_pll_audio_addr() -> usize {
    CCM_ANALOG_BASE + 0x70
}

#[allow(non_snake_case)]
#[inline(always)]
const fn CCM_ANALOG_PLL_AUDIO_BASE() -> usize {
    ccm_analog_pll_audio_addr()
}

/// Switches i.MX RT106x Audio PLL4 fractional ratio live between 44.1 kHz (`722.5344 MHz`)
/// and 48 kHz (`786.432 MHz`).
pub unsafe fn set_audio_pll_rate(rate_hz: u32) {
    unsafe {
        CCM_ANALOG_PLL_AUDIO.modify(|v| v | (1 << 16));
        mmio_modify32(CCM_ANALOG_MISC2, |v| v & 0xFF7F_7FFF);
        if rate_hz < 46_000 {
            CCM_ANALOG_PLL_AUDIO_NUM.write(1056);
            CCM_ANALOG_PLL_AUDIO_DENOM.write(10_000);
            CCM_ANALOG_PLL_AUDIO.modify(|v| (v & !((0b11 << 19) | (1 << 12) | 0x7F)) | 30 | (1 << 13));
        } else {
            CCM_ANALOG_PLL_AUDIO_NUM.write(768);
            CCM_ANALOG_PLL_AUDIO_DENOM.write(1_000);
            CCM_ANALOG_PLL_AUDIO.modify(|v| (v & !((0b11 << 19) | (1 << 12) | 0x7F)) | 32 | (1 << 13));
        }
        spin_wait_mask32(ccm_analog_pll_audio_addr(), 1 << 31, true, 200_000);
        CCM_ANALOG_PLL_AUDIO.modify(|v| v & !(1 << 16));
    }
}

/// Enables USB1 UTMI PHY PLL (480 MHz) and OTG clock gate (`0x00006f94` / `0x00006f44`).
pub unsafe fn enable_usb1_phy_clock() {
    unsafe {
        mmio_modify32(CCM_ANALOG_PLL_USB1, |v| v | (1 << 13) | (1 << 12) | (1 << 6));
        spin_wait_mask32(CCM_ANALOG_PLL_USB1, 1 << 31, true, 200_000);
        // Ensure USBOH3 clock gate enabled in CCGR6[0] (bits [1:0] = 0b11).
        mmio_modify32(CCM_CCGR6, |v| v | 0x3);
    }
}

/// 14 verified XBARA1 routes (`in_mux`, `out_sel`) from `FUN_000053bc`.
#[unsafe(link_section = ".rodata.itcm")]
static XBARA1_ROUTES: [(u8, u16); 14] = [
    (0x0E, 0x47),
    (0x0F, 0x48),
    (0x10, 0x42),
    (0x11, 0x43),
    (0x08, 0x4C),
    (0x09, 0x4D),
    (0x02, 0x51),
    (0x03, 0x52),
    (0x38, 0x67), // PIT_TRIGGER0 -> ADC_ETC_TRIG0
    (0x38, 0x68), // PIT_TRIGGER0 -> ADC_ETC_TRIG1
    (0x01, 0x23),
    (0x01, 0x24),
    (0x01, 0x25),
    (0x01, 0x26),
];

/// Programs GP-150 XBARA1 crossbar signal connections (`FUN_000053bc` + `FUN_0002aa8c`).
#[unsafe(link_section = ".text.itcm")]
pub unsafe fn xbara1_init() {
    unsafe {
        // XBARA1 SELn registers are 16-bit halfword wide (`FUN_0002aa8c`); 8-bit STRB writes do not latch.
        let mut i = 0;
        while i < XBARA1_ROUTES.len() {
            let (in_mux, out_sel) = XBARA1_ROUTES[i];
            let byte_off = out_sel as usize;
            let reg_addr = XBARA1_BASE + (byte_off & !1);
            let shift = (byte_off & 1) * 8;
            let cur = mmio_read16(reg_addr);
            let next = (cur & !(0x00FFu16 << shift)) | ((in_mux as u16) << shift);
            mmio_write16(reg_addr, next);
            i += 1;
        }
    }
}

/// Initializes PIT (`0x4008_4000`) channels `0..3` (`FUN_0001ed9c`) and enables `PIT_IRQn` (122).
pub unsafe fn pit_init(ch0_period_ticks: u32) {
    unsafe {
        // MCR = 1 (FRZ = 1, MDIS = 0) after clearing channels
        for ch in 0..4usize {
            let off = 0x100 + ch * 0x10;
            mmio_write32(PIT_BASE + off + 0x08, 0); // TCTRL = 0
            mmio_write32(PIT_BASE + off + 0x0C, 1); // TFLG = 1 (W1C)
        }
        mmio_modify32(PIT_BASE, |mcr| (mcr & !3) | 1);
        if ch0_period_ticks > 0 {
            mmio_write32(PIT_BASE + 0x100, ch0_period_ticks.saturating_sub(1)); // LDVAL0
            mmio_write32(PIT_BASE + 0x108, 0x3); // TEN | TIE (triggers XBARA1 ch 0 -> ADC_ETC)
        }
        nvic_enable_irq(PIT_IRQ, 1, 3);
    }
}

/// Clears PIT channel `ch` timeout flag (W1C).
#[inline(always)]
pub unsafe fn pit_clear_flag(ch: usize) {
    if ch < 4 {
        unsafe { mmio_write32(PIT_BASE + 0x10C + ch * 0x10, 1) };
    }
}

/// Initializes GPT1 (`0x401E_C000`) or GPT2 (`0x401F_0000`) free-running microsecond counter.
#[unsafe(link_section = ".text.itcm")]
pub unsafe fn gpt_init_free_run(base: usize) {
    unsafe {
        mmio_write32(base, 1 << 15); // CR[SWR]
        for _ in 0..64 {
            core::hint::spin_loop();
        }
        // CLKSRC = 1 (ipg_clk / MHz -> 1 MHz tick)
        let pr = (current_ipg_hz() / 1_000_000).saturating_sub(1);
        mmio_write32(base + 0x04, pr); // PR: prescaler -> 1 MHz
        mmio_write32(base, (1 << 6) | (1 << 9) | 1); // CLKSRC=ipg_clk | FRR | EN
    }
}

/// Explicitly clears sticky boot/updater flags in `IOMUXC_SNVS_GPR0` and `IOMUXC_SNVS_GPR1`
/// while preserving `SNVS_LPGPR` (`0xB0xx_xxxx` boot-stage / fault breadcrumb).
#[unsafe(link_section = ".text.itcm")]
pub unsafe fn clear_sticky_boot_flags() {
    unsafe {
        mmio_modify32(CCM_CCGR2, |v| v | (3 << 30)); // IOMUXC_SNVS_GPR
        mmio_modify32(CCM_CCGR5, |v| v | (0xF << 8)); // SNVS_HP / SNVS_LP
        dsb();
        isb();
        IOMUXC_SNVS_GPR0.write(0);
        IOMUXC_SNVS_GPR1.write(0);
        dsb();
        isb();
    }
}

const SNVS_HPCOMR: usize = 0x400D_4004;
const OCRAM_BOOT_STAGE_ADDR: usize = 0x2027_FF90;

#[inline(always)]
#[unsafe(link_section = ".text.itcm")]
unsafe fn snvs_unlock_lp_itcm() {
    unsafe {
        mmio_modify32(CCM_CCGR5, |v| v | (0xF << 8)); // SNVS_HP / SNVS_LP
        dsb();
        mmio_modify32(SNVS_HPCOMR, |v| v | (1 << 31)); // NPSWA_EN
        dsb();
    }
}

#[inline(always)]
#[unsafe(link_section = ".text.itcm")]
unsafe fn mirror_boot_stage_ocram(val: u32) {
    unsafe {
        core::ptr::write_volatile(OCRAM_BOOT_STAGE_ADDR as *mut u32, val);
        mmio_write32(0xE000_EF68, OCRAM_BOOT_STAGE_ADDR as u32 & !31); // SCB_DCCMVAC
        dsb();
    }
}

/// Reads the persisted boot stage from `SNVS_LPGPR`, falling back to OCRAM `0x2027_FF90`
/// if `SNVS_LPGPR` reads zero after a `WDOG1` reset.
#[unsafe(link_section = ".text.itcm")]
pub unsafe fn read_boot_stage() -> u32 {
    unsafe {
        snvs_unlock_lp_itcm();
        let lp = SNVS_LPGPR.read();
        if (lp >> 24) == 0xB0 || (lp >> 24) == 0xBF {
            return lp;
        }
        let oc = core::ptr::read_volatile(OCRAM_BOOT_STAGE_ADDR as *const u32);
        if (oc >> 24) == 0xB0 || (oc >> 24) == 0xBF {
            return oc;
        }
        lp
    }
}

/// Writes a persistent boot-stage breadcrumb into `SNVS_LPGPR` (`0x400D_4068`) and OCRAM
/// (`0x2027_FF90`), surviving soft resets and black-screen hangs so the next boot reports the stage.
#[unsafe(link_section = ".text.itcm")]
pub unsafe fn boot_stage_mark(stage: u8, detail: u16) {
    unsafe {
        snvs_unlock_lp_itcm();
        let val = 0xB000_0000 | ((stage as u32) << 16) | (detail as u32);
        SNVS_LPGPR.write(val);
        mirror_boot_stage_ocram(val);
    }
}

/// Writes a persistent exception breadcrumb (`0xBFVV_PPPP`) into `SNVS_LPGPR` and OCRAM before LCD checks.
#[unsafe(link_section = ".text.itcm")]
pub unsafe fn boot_fault_mark(vec: u32, pc: u32) {
    unsafe {
        snvs_unlock_lp_itcm();
        let val = 0xBF00_0000 | ((vec & 0xFF) << 16) | (pc & 0xFFFF);
        SNVS_LPGPR.write(val);
        mirror_boot_stage_ocram(val);
    }
}

/// Captures `(prev_lpgpr, src_srsr, entry_flags)` on entry to `reset_init()` strictly in ITCM
/// (zero DTCM reads/writes). Clears `IOMUXC_SNVS_GPR0/1` afterward while preserving `SNVS_LPGPR`.
#[unsafe(link_section = ".text.itcm")]
pub unsafe fn read_prev_boot_diag() -> (u32, u32, u32) {
    const SRC_SRSR: usize = 0x400F_8008;
    const USB1_USBCMD: usize = 0x402E_0140;
    const USB1_DEVICEADDR: usize = 0x402E_0154;
    unsafe {
        mmio_modify32(CCM_CCGR2, |v| v | (3 << 30)); // IOMUXC_SNVS_GPR
        snvs_unlock_lp_itcm();
        isb();
        let prev_lpgpr = read_boot_stage();
        let gpr0 = IOMUXC_SNVS_GPR0.read();
        let srsr = mmio_read32(SRC_SRSR);
        let usb_clk_on = (mmio_read32(CCM_CCGR6) & 0x3) != 0;
        let usb_rs = usb_clk_on && (mmio_read32(USB1_USBCMD) & 1) != 0;
        let usb_addr = usb_clk_on && (mmio_read32(USB1_DEVICEADDR) >> 25) != 0;
        let dcache_was_on = (SCB_CCR.read() & (1 << 16)) != 0;
        let icache_was_on = (SCB_CCR.read() & (1 << 17)) != 0;
        let mpu_was_on = (MPU_CTRL.read() & 1) != 0;
        let entry_flags = u32::from(usb_clk_on)
            | (u32::from(usb_rs) << 1)
            | (u32::from(usb_addr) << 2)
            | (u32::from(dcache_was_on) << 3)
            | (u32::from(icache_was_on) << 4)
            | (u32::from(mpu_was_on) << 5)
            | ((gpr0 & 0xFFFF) << 16);
        IOMUXC_SNVS_GPR0.write(0);
        IOMUXC_SNVS_GPR1.write(0);
        dsb();
        (prev_lpgpr, srsr, entry_flags)
    }
}

/// Performs clean, self-contained in-place hardware sanitization when arriving via a warm
/// software jump from the stock Mode 2 USB bootloader (where USB1 is still active/addressed).
/// Detaches & resets USB1, powers down & clock-gates USBPHY1 BEFORE `configure_clocks()` touches
/// `PLL_USB1`, and leaves watchdog disabling to `hal::system_init()`.
#[unsafe(link_section = ".text.itcm")]
pub unsafe fn sanitize_dirty_bootloader_jump() {
    const USB1_USBCMD: usize = 0x402E_0140;
    const USB1_USBINTR: usize = 0x402E_0148;
    const USB1_DEVICEADDR: usize = 0x402E_0154;
    const USBPHY1_PWD: usize = 0x400D_9000;
    const USBPHY1_CTRL_SET: usize = 0x400D_9034;
    unsafe {
        // Un-gate SNVS GPRs and clear any stale bootloader/updater flags (preserve SNVS_LPGPR breadcrumb).
        mmio_modify32(CCM_CCGR2, |v| v | (3 << 30)); // IOMUXC_SNVS_GPR
        mmio_modify32(CCM_CCGR5, |v| v | (0xF << 8)); // SNVS_HP / SNVS_LP
        dsb();
        isb();
        IOMUXC_SNVS_GPR0.write(0);
        IOMUXC_SNVS_GPR1.write(0);
        dsb();

        // Disable WDOG1 / WDOG2 / RTWDOG immediately in ITCM before any USB-detach spin loop
        // so a warm Mode 2 bootloader jump can never trigger a mid-boot watchdog reset.
        WDOG1_WMCR.modify(|v| v & !1);
        WDOG1_WCR.modify(|v| v & !(1 << 2));
        crate::hal::mmio_modify16(0x400D_0008, |v| v & !1); // WDOG2_WMCR
        crate::hal::mmio_modify16(0x400D_0000, |v| v & !(1 << 2)); // WDOG2_WCR
        let rtw_cs = mmio_read32(0x400B_C000); // RTWDOG_CS
        if (rtw_cs & (1 << 13)) != 0 {
            mmio_write32(0x400B_C004, 0xD928_C520); // RTWDOG_CNT 32-bit unlock
        } else {
            mmio_write32(0x400B_C004, 0xC520);
            mmio_write32(0x400B_C004, 0xD928);
        }
        mmio_write32(0x400B_C008, 0xFFFF); // RTWDOG_TOVAL
        mmio_write32(0x400B_C000, (rtw_cs & !(1 << 7)) | (1 << 5)); // EN=0, UPDATE=1
        dsb();

        // If USB1 is running/addressed (warm Mode 2 jump), detach & reset USB1 + power down/gate USBPHY1
        // cleanly BEFORE `configure_clocks()` reprograms `PLL_USB1`.
        let usb_clk_on = (mmio_read32(CCM_CCGR6) & 0x3) != 0;
        if usb_clk_on
            && ((mmio_read32(USB1_USBCMD) & 1) != 0 || (mmio_read32(USB1_DEVICEADDR) >> 25) != 0)
        {
            mmio_write32(USB1_USBINTR, 0);
            mmio_modify32(USB1_USBCMD, |v| v & !1); // Clear RS (detach pull-up)
            dsb();
            for _ in 0..1_500_000u32 {
                core::hint::spin_loop();
            }
            mmio_modify32(USB1_USBCMD, |v| v | (1 << 1)); // Controller RST
            let _ = spin_wait_mask32(USB1_USBCMD, 1 << 1, false, 200_000);
            mmio_write32(USBPHY1_PWD, 0x001E_1C00); // Power down all USBPHY1 analog blocks
            mmio_write32(USBPHY1_CTRL_SET, (1 << 31) | (1 << 30)); // Assert SFTRST | CLKGATE
            dsb();
            // Pure CPU spin (~120–150 ms) so macOS/Windows drops the Mode 2 bootloader cleanly.
            for _ in 0..12_000_000u32 {
                core::hint::spin_loop();
            }
            dsb();
            isb();
        }
    }
}

/// Disables NVIC IRQs, MPU (`0xE000_ED94`), cleans & invalidates L1 D/I-caches, updates
/// `IOMUXC_SNVS_GPR0` / `SNVS_LPGPR`, resets FlexSPI1 cleanly, waits `wait_us`, and performs either
/// a `WDOG1` SoC hardware reset (with `SCB_AIRCR` fallback) or `SCB_AIRCR.SYSRESETREQ`.
#[unsafe(link_section = ".text.itcm")]
unsafe fn prepare_and_reset_with_snvs_gpr0_and_lpgpr(
    gpr0_val: u32,
    lpgpr_val: Option<u32>,
    wait_us: u32,
    use_wdog_reset: bool,
) -> ! {
    unsafe {
        core::arch::asm!("cpsid if", options(nomem, nostack));
        dsb();
        isb();
        for i in 0..8 {
            mmio_write32(NVIC_ICER_BASE + i * 4, 0xFFFF_FFFF);
        }
        dsb();
        isb();
        if current_cpu_mhz() > 600 {
            let _ = set_arm_clock_core(600, true);
        }

        // Clean & invalidate all D-cache ways/sets (`0xE000_EF74`) BEFORE disabling D-cache
        // (ARM Cortex-M7 TRM requirement).
        if (SCB_CCR.read() & (1 << 16)) != 0 {
            SCB_CSSELR.write(0);
            dsb();
            isb();
            let ccsidr = SCB_CCSIDR.read();
            let sets_m1 = (ccsidr >> 13) & 0x7FFF;
            let ways_m1 = (ccsidr >> 3) & 0x3FF;
            let mut set = sets_m1;
            loop {
                let mut way = ways_m1;
                loop {
                    mmio_write32(SCB_DCCISW, ((way & 0x1FF) << 30) | ((set & 0x1FF) << 5));
                    if way == 0 {
                        break;
                    }
                    way -= 1;
                }
                if set == 0 {
                    break;
                }
                set -= 1;
            }
            dsb();
            SCB_CCR.modify(|v| v & !(1 << 16));
            dsb();
            isb();
        }

        // Disable I-cache and invalidate I-cache (`0xE000_EF50`).
        SCB_CCR.modify(|v| v & !(1 << 17));
        SCB_ICIALLU.write(0);
        dsb();
        isb();

        // Disable MPU (`0xE000_ED94`) and MemManage fault enable before soft reset.
        SCB_SHCSR.modify(|v| v & !(1 << 16));
        MPU_CTRL.write(0);
        dsb();
        isb();

        mmio_modify32(CCM_CCGR2, |v| v | (3 << 30)); // IOMUXC_SNVS_GPR
        snvs_unlock_lp_itcm();
        IOMUXC_SNVS_GPR0.write(gpr0_val);
        if let Some(mark) = lpgpr_val {
            SNVS_LPGPR.write(mark);
            mirror_boot_stage_ocram(mark);
        }
        dsb();
        if gpr0_val == 0 && IOMUXC_SNVS_GPR0.read() != 0 {
            IOMUXC_SNVS_GPR0.write(0);
        }
        dsb();
        isb();

        crate::flexspi::prepare_for_soc_reset();

        gpt_init_free_run(GPT1_BASE);
        if wait_us > 0 {
            let start = mmio_read32(GPT1_BASE + 0x24);
            let mut guard = 0u32;
            while mmio_read32(GPT1_BASE + 0x24).wrapping_sub(start) < wait_us && guard < 30_000_000 {
                core::hint::spin_loop();
                guard += 1;
            }
        }
        dsb();
        isb();

        if use_wdog_reset {
            mmio_modify32(CCM_CCGR3, |v| v | (3 << 16)); // WDOG1 clock gate CG8
            dsb();
            WDOG1_WMCR.modify(|v| v & !1);
            // WDA=1 (bit 5), WDE=1 (bit 2), SRS=0 (bit 4) -> internal software reset only,
            // never asserting external WDOG_B.
            WDOG1_WCR.write(0x0024);
            dsb();
            let w_start = mmio_read32(GPT1_BASE + 0x24);
            let mut w_guard = 0u32;
            while mmio_read32(GPT1_BASE + 0x24).wrapping_sub(w_start) < 50_000 && w_guard < 3_000_000
            {
                core::hint::spin_loop();
                w_guard += 1;
            }
        }

        let prigroup = SCB_AIRCR.read() & 0x0700;
        SCB_AIRCR.write(prigroup | 0x05FA_0004);
        dsb();
    }
    loop {
        core::hint::spin_loop();
    }
}

#[unsafe(link_section = ".text.itcm")]
pub unsafe fn reboot_to_bootloader() -> ! {
    unsafe { prepare_and_reset_with_snvs_gpr0_and_lpgpr(0x5A5A_5A5A, Some(0xB0DF_5A5A), 500_000, false) }
}

/// Resets cleanly into the newly programmed application in SPI NOR (`0x0003_8000`).
#[unsafe(link_section = ".text.itcm")]
pub unsafe fn system_reset_into_app() -> ! {
    unsafe { prepare_and_reset_with_snvs_gpr0_and_lpgpr(0, Some(0xB0AA_0000), 100_000, true) }
}

/// Performs a 1-shot clean internal `WDOG1` SoC hardware reset right after arriving from
/// a dirty Mode 2 USB bootloader jump, marking `SNVS_LPGPR = 0xB0C1_EAF0`.
#[unsafe(link_section = ".text.itcm")]
pub unsafe fn clean_soc_reset_after_bootloader() -> ! {
    unsafe { prepare_and_reset_with_snvs_gpr0_and_lpgpr(0, Some(0xB0C1_EAF0), 80_000, true) }
}

/// Auto-restarts the application after a logged fault while preserving `0xBFVV_PPPP` in `SNVS_LPGPR`.
#[unsafe(link_section = ".text.itcm")]
pub unsafe fn system_reset_into_app_preserving_fault() -> ! {
    unsafe { prepare_and_reset_with_snvs_gpr0_and_lpgpr(0, None, 100_000, true) }
}
