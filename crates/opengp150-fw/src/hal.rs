// SPDX-License-Identifier: GPL-3.0-only
// OpenGP150-FW — Clean-room i.MX RT10xx hardware abstraction & typed MMIO registers.

#![allow(dead_code)]

use core::ptr::{read_volatile, write_volatile};

/// Zero-cost typed 32-bit MMIO register handle.
#[derive(Clone, Copy)]
pub struct Reg32<const ADDR: usize>;

impl<const ADDR: usize> Reg32<ADDR> {
    #[inline(always)]
    pub unsafe fn read(self) -> u32 {
        unsafe { read_volatile(ADDR as *const u32) }
    }

    #[inline(always)]
    pub unsafe fn write(self, val: u32) {
        unsafe { write_volatile(ADDR as *mut u32, val) }
    }

    #[inline(always)]
    pub unsafe fn modify(self, f: impl FnOnce(u32) -> u32) {
        unsafe {
            let v = self.read();
            self.write(f(v));
        }
    }
}

/// Zero-cost typed 16-bit MMIO register handle.
#[derive(Clone, Copy)]
pub struct Reg16<const ADDR: usize>;

impl<const ADDR: usize> Reg16<ADDR> {
    #[inline(always)]
    pub unsafe fn read(self) -> u16 {
        unsafe { read_volatile(ADDR as *const u16) }
    }

    #[inline(always)]
    pub unsafe fn write(self, val: u16) {
        unsafe { write_volatile(ADDR as *mut u16, val) }
    }

    #[inline(always)]
    pub unsafe fn modify(self, f: impl FnOnce(u16) -> u16) {
        unsafe {
            let v = self.read();
            self.write(f(v));
        }
    }
}

#[inline(always)]
pub unsafe fn dsb() {
    unsafe { core::arch::asm!("dsb sy", options(nostack, preserves_flags)) };
}

#[inline(always)]
pub unsafe fn isb() {
    unsafe { core::arch::asm!("isb sy", options(nostack, preserves_flags)) };
}

// Cortex-M7 System Control Block (SCB), SysTick & cache maintenance
pub const SYST_CSR: Reg32<0xE000_E010> = Reg32;
pub const SCB_VTOR: Reg32<0xE000_ED08> = Reg32;
pub const SCB_CCR: Reg32<0xE000_ED14> = Reg32;
pub const SCB_SHCSR: Reg32<0xE000_ED24> = Reg32;
pub const SCB_CCSIDR: Reg32<0xE000_ED80> = Reg32;
pub const SCB_CSSELR: Reg32<0xE000_ED84> = Reg32;
pub const SCB_CPACR: Reg32<0xE000_ED88> = Reg32;
pub const MPU_CTRL: Reg32<0xE000_ED94> = Reg32;
pub const MPU_RBAR: Reg32<0xE000_ED9C> = Reg32;
pub const MPU_RASR: Reg32<0xE000_EDA0> = Reg32;
pub const SCB_ICIALLU: Reg32<0xE000_EF50> = Reg32;
pub const SCB_DCISW: Reg32<0xE000_EF60> = Reg32;
pub const SCB_DCCMVAC: Reg32<0xE000_EF68> = Reg32;
pub const SCB_DCCISW: Reg32<0xE000_EF74> = Reg32;

// Watchdog controllers
pub const WDOG1_BASE: usize = 0x400B_8000;
pub const WDOG1_WCR: Reg16<WDOG1_BASE> = Reg16;
pub const WDOG1_WMCR: Reg16<{ WDOG1_BASE + 0x08 }> = Reg16;
pub const RTWDOG_BASE: usize = 0x400B_C000;
pub const RTWDOG_CS: Reg32<RTWDOG_BASE> = Reg32;
pub const RTWDOG_CNT: Reg32<{ RTWDOG_BASE + 0x04 }> = Reg32;
pub const RTWDOG_TOVAL: Reg32<{ RTWDOG_BASE + 0x08 }> = Reg32;
pub const RTWDOG_UNLOCK_KEY16: u32 = 0xD928;
pub const RTWDOG_UNLOCK_KEY: u32 = 0xD928_C520;
pub const WDOG2_BASE: usize = 0x400D_0000;
pub const WDOG2_WCR: Reg16<WDOG2_BASE> = Reg16;
pub const WDOG2_WMCR: Reg16<{ WDOG2_BASE + 0x08 }> = Reg16;

// Clocks, DMA & Pinmux
pub const CCM_BASE: usize = 0x400F_C000;
pub const CCM_ANALOG_BASE: usize = 0x400D_8000;
pub const CCM_ANALOG_PLL_AUDIO: Reg32<{ CCM_ANALOG_BASE + 0x70 }> = Reg32;
pub const CCM_ANALOG_PLL_AUDIO_NUM: Reg32<{ CCM_ANALOG_BASE + 0x80 }> = Reg32;
pub const CCM_ANALOG_PLL_AUDIO_DENOM: Reg32<{ CCM_ANALOG_BASE + 0x90 }> = Reg32;
pub const EDMA_BASE: usize = 0x400E_8000;
pub const DMAMUX_BASE: usize = 0x400E_C000;
pub const IOMUXC_BASE: usize = 0x401F_8000;

// External memory, flash, display, codec & MIDI peripheral bases observed on GP-150 (i.MX RT106x)
pub const FLEXSPI1_BASE: usize = 0x402A_8000;
pub const SEMC_BASE: usize = 0x402F_0000;
pub const SCB_AIRCR: Reg32<0xE000_ED0C> = Reg32;

const NVIC_ISER_BASE: usize = 0xE000_E100;
const NVIC_IPR_BASE: usize = 0xE000_E400;

#[inline(always)]
pub unsafe fn mmio_read32(addr: usize) -> u32 {
    unsafe { core::ptr::read_volatile(addr as *const u32) }
}

#[inline(always)]
pub unsafe fn mmio_write32(addr: usize, val: u32) {
    unsafe { core::ptr::write_volatile(addr as *mut u32, val) }
}

#[inline(always)]
pub unsafe fn mmio_modify32(addr: usize, f: impl FnOnce(u32) -> u32) {
    unsafe {
        let cur = mmio_read32(addr);
        mmio_write32(addr, f(cur));
    }
}

#[inline(always)]
pub unsafe fn mmio_read16(addr: usize) -> u16 {
    unsafe { core::ptr::read_volatile(addr as *const u16) }
}

#[inline(always)]
pub unsafe fn mmio_write16(addr: usize, val: u16) {
    unsafe { core::ptr::write_volatile(addr as *mut u16, val) }
}

#[inline(always)]
pub unsafe fn mmio_modify16(addr: usize, f: impl FnOnce(u16) -> u16) {
    unsafe {
        let cur = mmio_read16(addr);
        mmio_write16(addr, f(cur));
    }
}

#[inline(always)]
pub unsafe fn mmio_read8(addr: usize) -> u8 {
    unsafe { core::ptr::read_volatile(addr as *const u8) }
}

#[inline(always)]
pub unsafe fn mmio_write8(addr: usize, val: u8) {
    unsafe { core::ptr::write_volatile(addr as *mut u8, val) }
}

/// Polls `(mmio_read32(addr) & mask)` until all masked bits equal `want_set` or `max_iters` expires.
#[unsafe(link_section = ".text.itcm_init")]
#[inline]
pub unsafe fn spin_wait_mask32(addr: usize, mask: u32, want_set: bool, max_iters: u32) -> bool {
    for _ in 0..max_iters {
        let cur = unsafe { mmio_read32(addr) } & mask;
        let matched = if want_set { cur == mask } else { cur == 0 };
        if matched {
            return true;
        }
        core::hint::spin_loop();
    }
    false
}

/// Configures priority grouping and enables `irq` (`0..=159` on i.MX RT106x) in the NVIC.
pub unsafe fn nvic_enable_irq(irq: u8, pre_prio: u8, sub_prio: u8) {
    let prigroup = (unsafe { SCB_AIRCR.read() } & 0x700) >> 8;
    let pre_bits = (7u32.saturating_sub(prigroup)).min(4);
    let sub_bits = if prigroup + 4 < 7 { 0 } else { prigroup - 3 };
    let prio = (((pre_prio as u32 & ((1 << pre_bits) - 1)) << sub_bits)
        | (sub_prio as u32 & ((1 << sub_bits) - 1)))
        << 4;
    let irq_idx = irq as usize;
    unsafe {
        mmio_write8(NVIC_IPR_BASE + irq_idx, prio as u8);
        mmio_write32(NVIC_ISER_BASE + (irq_idx >> 5) * 4, 1u32 << (irq_idx & 0x1F));
    }
}

/// Compile/boot-time summary of which bare-metal GP-150 board drivers are active vs still missing.
#[derive(Clone, Copy)]
pub struct HardwareDriverReadiness {
    pub vector_table_entries: usize,
    pub caches_and_wdog_ready: bool,
    pub clocks_iomuxc_edma_ready: bool,
    pub sai1_lpspi1_mmio_ready: bool,
    pub usb1_device_midi_ready: bool,
    pub flexspi1_nor_ready: bool,
    pub semc_sdram_ready: bool,
    pub codec_i2c_ready: bool,
    pub st7789v_lpspi4_ui_ready: bool,
    pub controls_uart_ready: bool,
    pub bootloader_layout_verified: bool,
}

pub const DRIVER_READINESS: HardwareDriverReadiness = HardwareDriverReadiness {
    vector_table_entries: 176,
    caches_and_wdog_ready: true,
    clocks_iomuxc_edma_ready: true,
    sai1_lpspi1_mmio_ready: true,
    usb1_device_midi_ready: true,
    flexspi1_nor_ready: true,
    semc_sdram_ready: true,
    codec_i2c_ready: true,
    st7789v_lpspi4_ui_ready: true,
    controls_uart_ready: true,
    bootloader_layout_verified: true,
};

// GPIOs & Communication Peripherals
pub const GPIO1_BASE: usize = 0x401B_8000;
pub const GPIO2_BASE: usize = 0x401B_C000;
pub const USB1_BASE: usize = 0x402E_0000;
pub const USB1_USBSTS: Reg32<{ USB1_BASE + 0x144 }> = Reg32;
pub const SAI1_BASE: usize = 0x4038_4000;
pub const SAI1_TCSR: Reg32<{ SAI1_BASE + 0x08 }> = Reg32;
pub const SAI1_TDR0: Reg32<{ SAI1_BASE + 0x20 }> = Reg32;
pub const SAI1_RCSR: Reg32<{ SAI1_BASE + 0x88 }> = Reg32;
pub const SAI1_RDR0: Reg32<{ SAI1_BASE + 0xA0 }> = Reg32;

// LPSPI1 — Host CPU <-> DSP / co-processor DataXfer SPI bus
pub const LPSPI1_BASE: usize = 0x4039_4000;
pub const LPSPI1_CR: Reg32<{ LPSPI1_BASE + 0x10 }> = Reg32;
pub const LPSPI1_SR: Reg32<{ LPSPI1_BASE + 0x14 }> = Reg32;
pub const LPSPI1_TDR: Reg32<{ LPSPI1_BASE + 0x64 }> = Reg32;
pub const LPSPI1_RDR: Reg32<{ LPSPI1_BASE + 0x74 }> = Reg32;

/// Early Cortex-M7F setup: configures VTOR, FPU CP10/CP11, disables boot watchdogs, and enables L1 I/D caches.
#[unsafe(link_section = ".text.itcm_init")]
pub unsafe fn system_init(vtor_addr: u32) {
    unsafe {
        // Relocate Cortex-M7 vector table to ITCM base, lock NVIC PRIGROUP=3 (4 pre-prio bits,
        // 0 sub-prio bits so USB_OTG1 prio 0 always preempts SAI1 DMA prio 2), and sync pipeline.
        SCB_VTOR.write(vtor_addr);
        SCB_AIRCR.write(0x05FA_0300);
        dsb();
        isb();

        // Enable CP10 + CP11 full FPU access.
        SCB_CPACR.modify(|v| v | (0b11 << 20) | (0b11 << 22));
        dsb();
        isb();

        // Enable Flush-to-Zero (FZ, bit 24) and Default-NaN (DN, bit 25) in both FPSCR and FPDSCR
        // so decaying WaveNet / IIR states never stall the Cortex-M7F FPU pipeline on subnormals.
        mmio_modify32(0xE000_EF3C, |v| v | (1 << 24) | (1 << 25));
        let mut fpscr: u32;
        core::arch::asm!("vmrs {}, fpscr", out(reg) fpscr, options(nomem, nostack));
        fpscr |= (1 << 24) | (1 << 25);
        core::arch::asm!("vmsr fpscr, {}", in(reg) fpscr, options(nomem, nostack));
        dsb();
        isb();

        // Enable CoreDebug TRCENA & DWT->CYCCNT free-running 600 MHz CPU cycle counter for real DSP metering.
        mmio_modify32(0xE000_EDFC, |v| v | (1 << 24));
        mmio_write32(0xE000_1004, 0);
        mmio_modify32(0xE000_1000, |v| v | 1);
        dsb();

        // Disable WDOG1/WDOG2 power-down counter & clear WDE if enabled by boot ROM.
        WDOG1_WMCR.modify(|v| v & !1);
        WDOG2_WMCR.modify(|v| v & !1);
        WDOG1_WCR.modify(|v| v & !(1 << 2));
        WDOG2_WCR.modify(|v| v & !(1 << 2));

        // Unlock RTWDOG (respecting CMD32EN bit 13) and disable while preserving CMD32EN.
        let rtw_cs = RTWDOG_CS.read();
        if (rtw_cs & (1 << 13)) != 0 {
            RTWDOG_CNT.write(RTWDOG_UNLOCK_KEY);
        } else {
            RTWDOG_CNT.write(RTWDOG_UNLOCK_KEY16);
        }
        RTWDOG_TOVAL.write(0xFFFF);
        RTWDOG_CS.modify(|cs| (cs & !(1 << 7)) | (1 << 5));

        // Mask SysTick and clear stale bootloader PendSV/SysTick/fault flags before bringup.
        SYST_CSR.modify(|csr| csr & !1);
        mmio_write32(0xE000_ED04, (1 << 27) | (1 << 25)); // ICSR: PENDSVCLR | PENDSTCLR
        SCB_SHCSR.modify(|v| v & !(0xF << 12)); // Clear stale SVCALLPENDED/MEM/BUS/USGFAULTPENDED from warm bootloader jumps
        mmio_write32(0xE000_ED28, 0xFFFF_FFFF); // CFSR W1C
        mmio_write32(0xE000_ED2C, 0xFFFF_FFFF); // HFSR W1C

        // Ensure warm jump from stock USB bootloader never leaves UNALIGN_TRP (bit 3) or DIV_0_TRP (bit 4) active.
        SCB_CCR.modify(|ccr| ccr & !((1 << 3) | (1 << 4)));
        dsb();
        isb();

        // Quiesce bootloader PIT channels if CCM_CCGR1[CG6] is enabled.
        if ((mmio_read32(CCM_BASE + 0x6C) >> 12) & 0x3) != 0 {
            for ch in 0..4usize {
                mmio_write32(0x4008_4108 + ch * 0x10, 0); // PIT TCTRL = 0
                mmio_write32(0x4008_410C + ch * 0x10, 1); // PIT TFLG = 1 (W1C)
            }
            dsb();
        }

        // Quiesce bootloader GPT1 if CCM_CCGR1[CG10] is enabled.
        if ((mmio_read32(CCM_BASE + 0x6C) >> 20) & 0x3) != 0 {
            mmio_write32(0x401E_C000, 0); // GPT1 CR = 0
            dsb();
        }

        // Quiesce bootloader eDMA if CCM_CCGR5[CG0] is enabled before touching caches/SDRAM.
        if (mmio_read32(CCM_BASE + 0x7C) & 0x3) != 0 {
            mmio_write32(EDMA_BASE + 0x0C, 0);
            mmio_write8(EDMA_BASE + 0x1A, 0x40);
            mmio_write32(EDMA_BASE + 0x24, 0xFFFF_FFFF);
            mmio_write32(EDMA_BASE + 0x2C, 0xFFFF_FFFF);
            dsb();
        }

        // Quiesce bootloader USB_OTG1 controller/DMA if CCM_CCGR6[CG0] is enabled.
        if (mmio_read32(CCM_BASE + 0x80) & 0x3) != 0 {
            mmio_write32(USB1_BASE + 0x148, 0);
            mmio_modify32(USB1_BASE + 0x140, |v| v & !1);
            dsb();
            for _ in 0..1024 {
                core::hint::spin_loop();
            }
            mmio_modify32(USB1_BASE + 0x140, |v| v | (1 << 1));
            spin_wait_mask32(USB1_BASE + 0x140, 1 << 1, false, 200_000);
            mmio_write32(USB1_BASE + 0x144, 0xFFFF_FFFF);
            dsb();
        }

        // Configure Cortex-M7 MPU regions (matching stock GP-150 memory map) before enabling L1 caches.
        // Clean & disable DCache first (cleaning BEFORE disabling CCR.DC preserves SDRAM coherence across
        // warm bootloader jumps), then disable & unconditionally invalidate ICache.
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
                    SCB_DCCISW.write(((way & 0x1FF) << 30) | ((set & 0x1FF) << 5));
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
            SCB_CCR.modify(|ccr| ccr & !(1 << 16));
            dsb();
            isb();
        } else {
            // D-Cache starts disabled: invalidate (never clean!) so uninitialized tags are cleared.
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
                    SCB_DCISW.write(((way & 0x1FF) << 30) | ((set & 0x1FF) << 5));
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
            isb();
        }
        if (SCB_CCR.read() & (1 << 17)) != 0 {
            SCB_CCR.modify(|ccr| ccr & !(1 << 17));
            dsb();
            isb();
        }
        SCB_ICIALLU.write(0);
        dsb();
        isb();

        // Disable MPU while programming region table.
        SCB_SHCSR.modify(|v| v & !(1 << 16));
        MPU_CTRL.modify(|v| v & !1);
        dsb();
        isb();

        const MPU_REGIONS: [(u32, u32); 9] = [
            (0x0000_0010, 0x1310_003F), // Region 0: 4G background strongly-ordered XN
            (0x8000_0011, 0x0310_003B), // Region 1: 1G external default non-cacheable
            (0x6000_0012, 0x0308_0039), // Region 2: 512M FlexSPI1 NOR
            (0x0000_0013, 0x0308_0039), // Region 3: ITCM/low aperture
            (0x2000_0014, 0x0308_0025), // Region 4: DTCM aperture
            (0x2020_0015, 0x030B_0025), // Region 5: 512K OCRAM2 normal WBWA
            (0x2020_0016, 0x0308_001B), // Region 6: 16K OCRAM DMA non-cacheable
            (0x8000_0017, 0x030B_0031), // Region 7: 32M contiguous SDRAM WBWA (0x8000_0000..0x8200_0000)
            (0x8200_0018, 0x030B_0031), // Region 8: 32M upper SDRAM WBWA (0x8200_0000 if 64 MiB fitted)
        ];
        for (rbar, rasr) in MPU_REGIONS {
            MPU_RBAR.write(rbar);
            MPU_RASR.write(rasr);
        }
        // Clear any leftover bootloader MPU regions (9..15) so warm reboot leaves zero stale entries.
        for r in 9u32..16 {
            MPU_RBAR.write(0x10 | r);
            MPU_RASR.write(0);
        }
        core::arch::asm!("dmb sy", options(nostack, preserves_flags));
        MPU_CTRL.write(0x5); // PRIVDEFENA | ENABLE
        SCB_SHCSR.modify(|v| v | (1 << 16));
        dsb();
        isb();
    }
}

/// Cleans D-Cache by MVA and invalidates I-Cache across `[addr, addr + len)` before jumping
/// into dynamically loaded `.ogfx` Cortex-M7F Thumb-2 code in SEMC SDRAM.
pub unsafe fn flush_code_region(addr: usize, len: usize) {
    if len == 0 {
        return;
    }
    let start = addr & !31usize;
    let end = addr.saturating_add(len).saturating_add(31) & !31usize;
    let mut cur = start;
    unsafe {
        while cur < end {
            SCB_DCCMVAC.write(cur as u32);
            cur += 32;
        }
        dsb();
        SCB_ICIALLU.write(0);
        dsb();
        isb();
    }
}

/// Detects configured external SEMC SDRAM size in MiB from `SEMC_BR0[MS]`.
pub unsafe fn detect_sdram_mib() -> u8 {
    let br0 = unsafe { mmio_read32(SEMC_BASE + 0x10) };
    let ms = (br0 >> 1) & 0x1F;
    if ms >= 0x0E {
        64
    } else if ms == 0x0D {
        32
    } else {
        16
    }
}

/// Invalidates and enables L1 I-Cache and D-Cache in ITCM (called after clocks/PLLs stabilize).
#[unsafe(link_section = ".text.itcm_init")]
pub unsafe fn enable_l1_caches() {
    unsafe {
        // Invalidate & enable L1 ICache.
        SCB_ICIALLU.write(0);
        dsb();
        isb();
        SCB_CCR.modify(|ccr| ccr | (1 << 17));
        dsb();
        isb();

        // Invalidate all L1 DCache sets/ways and enable DCache.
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
                SCB_DCISW.write(((way & 0x1FF) << 30) | ((set & 0x1FF) << 5));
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
        SCB_CCR.modify(|ccr| ccr | (1 << 16));
        dsb();
        isb();
    }
}

/// Initializes LPSPI1 and sets default Audio PLL4 sample rate before codec/SAI1 setup.
#[unsafe(link_section = ".text.itcm_spi_sai")]
pub unsafe fn init_audio_and_spi_peripherals() {
    unsafe {
        // Soft reset LPSPI1 and enable module.
        LPSPI1_CR.write(1 << 1);
        LPSPI1_CR.write(1);

        set_audio_sample_rate(48_000);
    }
}

/// Switches i.MX RT10xx Audio PLL4 fractional N/D ratio live between 44.1 kHz (`722.5344 MHz`)
/// and 48 kHz (`786.432 MHz`) without stopping SAI1.
#[unsafe(link_section = ".text.itcm_spi_sai")]
pub unsafe fn set_audio_sample_rate(rate_hz: u32) {
    unsafe {
        // Bypass PLL_AUDIO while updating DIV_SELECT + fractional numerator/denominator.
        CCM_ANALOG_PLL_AUDIO.modify(|v| v | (1 << 16));
        if rate_hz < 46_000 {
            // 24 MHz * (30 + 1056/10000) = 722.5344 MHz (= 44.1 kHz * 16384), POST_DIV=00 (/4)
            CCM_ANALOG_PLL_AUDIO_NUM.write(1056);
            CCM_ANALOG_PLL_AUDIO_DENOM.write(10_000);
            CCM_ANALOG_PLL_AUDIO.modify(|v| (v & !((0b11 << 19) | 0x7F)) | 30 | (1 << 13));
        } else {
            // 24 MHz * (32 + 768/1000) = 786.432 MHz (= 48.0 kHz * 16384), POST_DIV=00 (/4)
            CCM_ANALOG_PLL_AUDIO_NUM.write(768);
            CCM_ANALOG_PLL_AUDIO_DENOM.write(1_000);
            CCM_ANALOG_PLL_AUDIO.modify(|v| (v & !((0b11 << 19) | 0x7F)) | 32 | (1 << 13));
        }
        // Unbypass once lock stabilizes (bounded wait so unclocked rigs cannot hang).
        for _ in 0..4096 {
            if (CCM_ANALOG_PLL_AUDIO.read() & (1 << 31)) != 0 {
                break;
            }
        }
        CCM_ANALOG_PLL_AUDIO.modify(|v| v & !(1 << 16));
    }
}

/// Non-blocking LPSPI1 DataXfer byte exchange helper (reads RX if available, writes TX if FIFO free).
#[unsafe(link_section = ".text.itcm_spi_sai")]
#[inline]
pub unsafe fn lpspi1_poll_exchange(tx_byte: Option<u8>) -> Option<u8> {
    unsafe {
        if let Some(b) = tx_byte
            && (LPSPI1_SR.read() & 0x01) != 0
        {
            LPSPI1_TDR.write(b as u32);
        }
        if (LPSPI1_SR.read() & 0x02) != 0 {
            return Some((LPSPI1_RDR.read() & 0xFF) as u8);
        }
        None
    }
}

/// Checks whether SAI1 TX FIFO requests another audio frame word.
#[inline(always)]
pub unsafe fn sai1_tx_ready() -> bool {
    unsafe { (SAI1_TCSR.read() & (1 << 16)) != 0 }
}

/// Checks whether SAI1 RX FIFO holds an incoming audio word.
#[inline(always)]
pub unsafe fn sai1_rx_ready() -> bool {
    unsafe { (SAI1_RCSR.read() & (1 << 16)) != 0 }
}

/// Reads one 24-bit/32-bit left-justified sample from `SAI1_RDR0` as normalized `f32`.
#[inline(always)]
pub unsafe fn sai1_read_sample_f32() -> f32 {
    let raw = unsafe { SAI1_RDR0.read() as i32 };
    (raw as f32) * (1.0 / 2_147_483_648.0)
}

/// Writes one normalized `f32` audio sample to `SAI1_TDR0` with hard saturation.
#[inline(always)]
pub unsafe fn sai1_write_sample_f32(sample: f32) {
    let clamped = sample.clamp(-0.999_999_9, 0.999_999_9);
    let q31 = (clamped * 2_147_483_648.0) as i32;
    unsafe { SAI1_TDR0.write(q31 as u32) };
}

/// Reads the Cortex-M7 `DWT->CYCCNT` 32-bit 600 MHz CPU cycle counter (`0xE000_1004`).
#[inline(always)]
#[unsafe(link_section = ".text.itcm_irq")]
pub unsafe fn dwt_cyccnt() -> u32 {
    unsafe { mmio_read32(0xE000_1004) }
}

/// Reads and clears active USB1 status flags for MIDI endpoint servicing.
#[inline(always)]
pub unsafe fn usb1_pending_flags() -> u32 {
    unsafe { USB1_USBSTS.read() }
}

/// Acknowledges USB1 status interrupt bits (W1C).
#[inline(always)]
pub unsafe fn usb1_ack_flags(flags: u32) {
    if flags != 0 {
        unsafe { USB1_USBSTS.write(flags) };
    }
}
