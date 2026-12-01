// SPDX-License-Identifier: GPL-3.0-only
// OpenGP150-Recover shared bare-metal OCRAM hardware helpers for NXP i.MX RT106x.

#![cfg_attr(target_os = "none", no_std)]

#[cfg(target_os = "none")]
pub mod bare {
    use opengp150_core::fcb::IMXRT_IVT_HEADER;

    pub const FLEXSPI1_BASE: usize = 0x402A_8000;
    pub const MCR0: usize = FLEXSPI1_BASE + 0x00;
    pub const MCR2: usize = FLEXSPI1_BASE + 0x08;
    pub const AHBCR: usize = FLEXSPI1_BASE + 0x0C;
    pub const INTEN: usize = FLEXSPI1_BASE + 0x10;
    pub const INTR: usize = FLEXSPI1_BASE + 0x14;
    pub const LUTKEY: usize = FLEXSPI1_BASE + 0x18;
    pub const LUTCR: usize = FLEXSPI1_BASE + 0x1C;
    pub const FLSHA1CR0: usize = FLEXSPI1_BASE + 0x60;
    pub const FLSHA2CR0: usize = FLEXSPI1_BASE + 0x64;
    pub const FLSHB1CR0: usize = FLEXSPI1_BASE + 0x68;
    pub const FLSHB2CR0: usize = FLEXSPI1_BASE + 0x6C;
    pub const FLSHA1CR1: usize = FLEXSPI1_BASE + 0x70;
    pub const FLSHA1CR2: usize = FLEXSPI1_BASE + 0x80;
    pub const IPCR0: usize = FLEXSPI1_BASE + 0xA0;
    pub const IPCR1: usize = FLEXSPI1_BASE + 0xA4;
    pub const IPCMD: usize = FLEXSPI1_BASE + 0xB0;
    pub const IPRXFCR: usize = FLEXSPI1_BASE + 0xB8;
    pub const IPTXFCR: usize = FLEXSPI1_BASE + 0xBC;
    pub const DLLACR: usize = FLEXSPI1_BASE + 0xC0;
    pub const DLLBCR: usize = FLEXSPI1_BASE + 0xC8;
    pub const STS0: usize = FLEXSPI1_BASE + 0xE0;
    pub const STS1: usize = FLEXSPI1_BASE + 0xE4;
    pub const RFDR0: usize = FLEXSPI1_BASE + 0x100;
    pub const TFDR0: usize = FLEXSPI1_BASE + 0x180;
    pub const LUT0: usize = FLEXSPI1_BASE + 0x200;
    pub const LUT_LOCK_KEY: u32 = 0x5AF0_5AF0;

    pub const CCM_CSCMR1: usize = 0x400F_C01C;
    pub const CCM_CDHIPR: usize = 0x400F_C048;
    pub const CCM_CCGR2: usize = 0x400F_C070;
    pub const CCM_CCGR4: usize = 0x400F_C078;
    pub const CCM_CCGR5: usize = 0x400F_C07C;
    pub const CCM_CCGR6: usize = 0x400F_C080;
    pub const CCM_ANALOG_PLL_USB1: usize = 0x400D_8010;
    pub const IOMUXC_BASE: usize = 0x401F_8000;
    pub const IOMUXC_SNVS_GPR0: usize = 0x400A_4000;
    pub const SCB_AIRCR: usize = 0xE000_ED0C;
    pub const SCB_CCR: usize = 0xE000_ED14;
    pub const SCB_CCSIDR: usize = 0xE000_ED80;
    pub const SCB_CSSELR: usize = 0xE000_ED84;
    pub const MPU_CTRL: usize = 0xE000_ED94;
    pub const SCB_ICIALLU: usize = 0xE000_EF50;
    pub const SCB_DCCISW: usize = 0xE000_EF74;
    pub const STATUS_OCRAM: usize = 0x2020_0100;

    #[repr(u8)]
    #[derive(Clone, Copy)]
    pub enum Seq {
        QuadOutput6b = 0,
        ReadStatus1 = 1,
        ReadStatus2 = 2,
        WriteEnable = 3,
        EraseSector4k = 4,
        WriteStatus2 = 5,
        WriteStatus1 = 6,
        FastRead0b = 7,
        ReadSingle03 = 8,
        PageProgram02 = 9,
        ReadJedecId = 10,
        ReadStatus3 = 11,
        WriteStatus3 = 12,
    }

    pub const RECOVER_LUT: [u32; 64] = [
        // Seq 0: 0x6B Quad Output Fast Read (1-1-4, 8 dummy)
        0x0818_046B, 0x2604_3208, 0, 0,
        // Seq 1: 0x05 Read SR1
        0x2404_0405, 0, 0, 0,
        // Seq 2: 0x35 Read SR2
        0x2404_0435, 0, 0, 0,
        // Seq 3: 0x06 Write Enable
        0x0000_0406, 0, 0, 0,
        // Seq 4: 0x20 Erase Sector 4 KB
        0x0818_0420, 0, 0, 0,
        // Seq 5: 0x31 Write SR2
        0x2004_0431, 0, 0, 0,
        // Seq 6: 0x01 Write SR1 (+ optional SR2)
        0x2004_0401, 0, 0, 0,
        // Seq 7: 0x0B Fast Read (1-1-1, 8 dummy)
        0x0818_040B, 0x2404_3008, 0, 0,
        // Seq 8: 0x03 Read (1-1-1, 0 dummy)
        0x0818_0403, 0x0000_2404, 0, 0,
        // Seq 9: 0x02 Page Program (1-1-1)
        0x0818_0402, 0x0000_2004, 0, 0,
        // Seq 10: 0x9F Read JEDEC ID
        0x2404_049F, 0, 0, 0,
        // Seq 11: 0x15 Read SR3
        0x2404_0415, 0, 0, 0,
        // Seq 12: 0x11 Write SR3
        0x2004_0411, 0, 0, 0,
        // Seq 13..15 unused
        0, 0, 0, 0,
        0, 0, 0, 0,
        0, 0, 0, 0,
    ];

    #[repr(C)]
    pub struct BootData {
        pub start: u32,
        pub length: u32,
        pub plugin: u32,
    }
    unsafe impl Sync for BootData {}

    #[repr(C)]
    pub struct BootIvt {
        pub hdr: u32,
        pub entry: unsafe extern "C" fn() -> !,
        pub reserved1: u32,
        pub dcd: u32,
        pub boot_data: *const BootData,
        pub self_ptr: *const BootIvt,
        pub csf: u32,
        pub reserved2: u32,
    }
    unsafe impl Sync for BootIvt {}

    pub const fn make_ivt_header() -> u32 {
        IMXRT_IVT_HEADER
    }

    #[inline(always)]
    pub unsafe fn dsb() {
        unsafe { core::arch::asm!("dsb sy", options(nostack, preserves_flags)) };
    }

    #[inline(always)]
    pub unsafe fn isb() {
        unsafe { core::arch::asm!("isb sy", options(nostack, preserves_flags)) };
    }

    #[inline(always)]
    pub unsafe fn r32(addr: usize) -> u32 {
        unsafe { core::ptr::read_volatile(addr as *const u32) }
    }

    #[inline(always)]
    pub unsafe fn w32(addr: usize, val: u32) {
        unsafe { core::ptr::write_volatile(addr as *mut u32, val) }
    }

    #[inline(always)]
    pub unsafe fn m32(addr: usize, f: impl FnOnce(u32) -> u32) {
        unsafe { w32(addr, f(r32(addr))) }
    }

    #[inline(always)]
    pub unsafe fn w16(addr: usize, val: u16) {
        unsafe { core::ptr::write_volatile(addr as *mut u16, val) }
    }

    #[inline(always)]
    pub unsafe fn r16(addr: usize) -> u16 {
        unsafe { core::ptr::read_volatile(addr as *const u16) }
    }

    pub unsafe fn wait_mask32(addr: usize, mask: u32, set: bool, mut limit: u32) -> bool {
        while limit > 0 {
            let v = unsafe { r32(addr) };
            let cond = if set { (v & mask) == mask } else { (v & mask) == 0 };
            if cond {
                return true;
            }
            core::hint::spin_loop();
            limit -= 1;
        }
        false
    }

    pub unsafe fn write_status(step: u32, err: u32, jedec: u32, sr1: u32, sr2: u32, ivt0: u32) {
        unsafe {
            w32(STATUS_OCRAM + 0x00, 0x5245_434F); // "RECO"
            w32(STATUS_OCRAM + 0x04, step);
            w32(STATUS_OCRAM + 0x08, err);
            w32(STATUS_OCRAM + 0x0C, jedec);
            w32(STATUS_OCRAM + 0x10, sr1);
            w32(STATUS_OCRAM + 0x14, sr2);
            w32(STATUS_OCRAM + 0x18, ivt0);
        }
    }

    pub unsafe fn zero_bss(sbss: *mut u32, ebss: *mut u32) {
        unsafe {
            let mut p = sbss;
            while p < ebss {
                p.write_volatile(0);
                p = p.add(1);
            }
        }
    }

    pub unsafe fn disable_watchdogs() {
        unsafe {
            for &wdog in &[0x400B_8000usize, 0x400D_0000usize] {
                let wcr = r16(wdog);
                if (wcr & 0x0004) != 0 {
                    w16(wdog, wcr & !0x0004);
                }
            }
            let rtwdog_cs = r32(0x400B_C000);
            if (rtwdog_cs & (1 << 7)) != 0 {
                w32(0x400B_C004, 0xD928_C520);
                let mut t = 1000u32;
                while t > 0 && (r32(0x400B_C000) & (1 << 11)) == 0 {
                    t -= 1;
                }
                w32(0x400B_C000, (rtwdog_cs & !(1 << 7)) | (1 << 5) | (1 << 13));
                w32(0x400B_C008, 0xFFFF);
            }
        }
    }

    pub unsafe fn disable_mpu_and_caches() {
        unsafe {
            dsb();
            isb();
            w32(MPU_CTRL, 0);
            dsb();
            isb();
            let ccr = r32(SCB_CCR);
            if (ccr & (1 << 16)) != 0 {
                w32(SCB_CSSELR, 0);
                dsb();
                m32(SCB_CCR, |v| v & !(1 << 16));
                dsb();
                let ccsidr = r32(SCB_CCSIDR);
                let sets_m1 = (ccsidr >> 13) & 0x7FFF;
                let ways_m1 = (ccsidr >> 3) & 0x3FF;
                let mut set = sets_m1;
                loop {
                    let mut way = ways_m1;
                    loop {
                        w32(SCB_DCCISW, ((way & 0x1FF) << 30) | ((set & 0x1FF) << 5));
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
            }
            m32(SCB_CCR, |v| v & !(1 << 17));
            w32(SCB_ICIALLU, 0);
            dsb();
            isb();
        }
    }

    pub unsafe fn enable_usb1_phy_clock() {
        unsafe {
            m32(CCM_ANALOG_PLL_USB1, |v| v | (1 << 13) | (1 << 12) | (1 << 6));
            let _ = wait_mask32(CCM_ANALOG_PLL_USB1, 1 << 31, true, 200_000);
            m32(CCM_CCGR6, |v| v | 0x3);
        }
    }

    pub unsafe fn init_clocks_and_flexspi() {
        unsafe {
            // Ensure PLL3 (480 MHz) is running before selecting pll3_sw_clk for FlexSPI1.
            enable_usb1_phy_clock();

            w32(CCM_CCGR2, r32(CCM_CCGR2) | (3 << 30)); // IOMUXC_SNVS_GPR
            w32(CCM_CCGR4, r32(CCM_CCGR4) | (3 << 2));  // IOMUXC
            w32(CCM_CCGR5, r32(CCM_CCGR5) | (3 << 28)); // IOMUXC_SNVS

            // Gate FlexSPI1 root clock off cleanly while switching mux/divider: PLL3 480 MHz / 8 = 60 MHz.
            m32(CCM_CCGR6, |v| v & !(3 << 10));
            let _ = wait_mask32(CCM_CDHIPR, 0xFFFF_FFFF, false, 100_000);
            m32(CCM_CSCMR1, |v| {
                (v & !((3 << 29) | (7 << 23))) | (1 << 29) | (7 << 23)
            });
            let _ = wait_mask32(CCM_CDHIPR, 0xFFFF_FFFF, false, 100_000);
            m32(CCM_CCGR6, |v| v | (3 << 10)); // FLEXSPI1

            // FlexSPI1 pins GPIO_SD_B1_05..11 (DQS, DATA3..0, SS0, SCK): ALT1 + SION (0x11) + high speed pad.
            const FLEXSPI_MUX: [usize; 7] = [0x1E8, 0x1EC, 0x1F0, 0x1F4, 0x1F8, 0x1FC, 0x200];
            const FLEXSPI_PAD: [usize; 7] = [0x3D8, 0x3DC, 0x3E0, 0x3E4, 0x3E8, 0x3EC, 0x3F0];
            for (&mux_off, &pad_off) in FLEXSPI_MUX.iter().zip(FLEXSPI_PAD.iter()) {
                w32(IOMUXC_BASE + mux_off, 0x11);
                w32(IOMUXC_BASE + pad_off, 0x0001_B0B0);
            }
            // IOMUXC FlexSPI1A daisy-chain SELECT_INPUT registers (DQS, DATA0..3, SCK).
            for &daisy_off in &[0x4A4usize, 0x4A8, 0x4AC, 0x4B0, 0x4B4, 0x4C8] {
                w32(IOMUXC_BASE + daisy_off, 0);
            }

            // Reset controller cleanly first, configure under MDIS=1, then unlock/load LUT and enable.
            m32(MCR0, |v| v & !(1 << 1));
            m32(MCR0, |v| v | (1 << 0));
            let _ = wait_mask32(MCR0, 1 << 0, false, 100_000);

            w32(MCR0, 0xFFFF_8102); // MDIS=1, RXCLKSRC=0 (internal loopback), SERCLKDIV=1 -> 30 MHz SCLK
            w32(INTEN, 0);
            w32(INTR, 0xFFFF_FFFF);

            w32(FLSHA1CR0, 0x4000); // 16 MiB
            w32(FLSHA2CR0, 0);
            w32(FLSHB1CR0, 0);
            w32(FLSHB2CR0, 0);
            w32(FLSHA1CR1, (2 << 16) | (3 << 5) | 3); // CSINTERVAL=2, TCSS=3, TCSH=3
            w32(FLSHA1CR2, 0);
            m32(MCR2, |v| v | (1 << 11));
            m32(AHBCR, |v| v | (1 << 3) | (1 << 4) | (1 << 5));
            w32(DLLACR, 0x100);
            w32(DLLBCR, 0x100);
            w32(MCR0, 0xFFFF_8100); // MDIS=0

            w32(LUTKEY, LUT_LOCK_KEY);
            w32(LUTCR, 0x2);
            let mut i = 0usize;
            while i < 64 {
                w32(LUT0 + i * 4, RECOVER_LUT[i]);
                i += 1;
            }
            w32(LUTKEY, LUT_LOCK_KEY);
            w32(LUTCR, 0x1);

            m32(MCR0, |v| v | (1 << 0)); // SWRESET after LUT/CR setup
            let _ = wait_mask32(MCR0, 1 << 0, false, 100_000);
            m32(MCR0, |v| v & !(1 << 1));
            let _ = wait_mask32(STS0, 0x3, true, 500_000);
        }
    }

    unsafe fn set_rxclksrc_div(mode: u32, serclkdiv: u32) {
        unsafe {
            m32(MCR0, |v| {
                let cleared = v & !((1 << 1) | (0x3 << 4) | (0x7 << 8));
                cleared | ((mode & 0x3) << 4) | ((serclkdiv & 0x7) << 8)
            });
            m32(MCR0, |v| v | (1 << 0)); // SWRESET
            let _ = wait_mask32(MCR0, 1 << 0, false, 100_000);
            m32(MCR0, |v| v & !(1 << 1));
            let _ = wait_mask32(STS0, 0x3, true, 500_000);
        }
    }

    pub unsafe fn set_rxclksrc(mode: u32) {
        unsafe { set_rxclksrc_div(mode, 1) };
    }

    pub unsafe fn exec_ip_cmd(
        seq: Seq,
        addr: u32,
        rx_buf: Option<&mut [u8]>,
        tx_data: Option<&[u8]>,
    ) -> bool {
        let data_len = rx_buf
            .as_ref()
            .map_or_else(|| tx_data.map_or(0, |t| t.len()), |r| r.len());
        unsafe {
            if !wait_mask32(STS0, 0x3, true, 500_000) {
                return false;
            }
            w32(INTR, 0xFFFF);
            w32(IPRXFCR, 1);
            w32(IPTXFCR, 1);

            w32(IPCR0, addr);
            w32(
                IPCR1,
                ((data_len as u32) & 0xFFFF) | (((seq as u32) & 0x0F) << 16),
            );
            w32(IPCMD, 1);

            if let Some(tx) = tx_data {
                let mut offset = 0usize;
                while offset < tx.len() {
                    if !wait_mask32(INTR, 1 << 6, true, 200_000) {
                        return false;
                    }
                    let mut word_idx = 0usize;
                    while word_idx < 2 && offset < tx.len() {
                        let mut w = 0u32;
                        let mut b = 0usize;
                        while b < 4 {
                            if offset + b < tx.len() {
                                w |= (tx[offset + b] as u32) << (b * 8);
                            }
                            b += 1;
                        }
                        w32(TFDR0 + word_idx * 4, w);
                        offset += 4;
                        word_idx += 1;
                    }
                    w32(INTR, 1 << 6);
                }
            }

            if let Some(rx) = rx_buf {
                let mut offset = 0usize;
                while offset < rx.len() {
                    if !wait_mask32(INTR, 1 << 5, true, 16) {
                        let mut got = false;
                        let mut i = 0u32;
                        while i < 200_000 {
                            if (r32(INTR) & ((1 << 5) | 1)) != 0 {
                                got = true;
                                break;
                            }
                            core::hint::spin_loop();
                            i += 1;
                        }
                        if !got {
                            return false;
                        }
                    }
                    let mut word_idx = 0usize;
                    while word_idx < 2 && offset < rx.len() {
                        let w = r32(RFDR0 + word_idx * 4);
                        let mut b = 0usize;
                        while b < 4 {
                            if offset + b < rx.len() {
                                rx[offset + b] = ((w >> (b * 8)) & 0xFF) as u8;
                            }
                            b += 1;
                        }
                        offset += 4;
                        word_idx += 1;
                    }
                    w32(INTR, 1 << 5);
                }
            }

            let ok = wait_mask32(INTR, 1 << 0, true, 500_000);
            let err = (r32(INTR) & 0x1A) != 0;
            w32(INTR, 0xFFFF);
            let _ = r32(STS1);
            ok && !err && wait_mask32(STS0, 0x3, true, 500_000)
        }
    }

    pub unsafe fn wait_wip_clear() -> bool {
        let mut sr1 = [0u8; 1];
        let mut i = 0u32;
        while i < 500_000 {
            if !unsafe { exec_ip_cmd(Seq::ReadStatus1, 0, Some(&mut sr1), None) } {
                return false;
            }
            if (sr1[0] & 0x01) == 0 {
                return true;
            }
            i += 1;
        }
        false
    }

    pub unsafe fn read_flash(seq: Seq, mut addr: u32, dst: &mut [u8]) -> bool {
        let mut off = 0usize;
        while off < dst.len() {
            let chunk = core::cmp::min(128, dst.len() - off);
            if !unsafe { exec_ip_cmd(seq, addr, Some(&mut dst[off..off + chunk]), None) } {
                return false;
            }
            addr += chunk as u32;
            off += chunk;
        }
        true
    }

    /// Read-only inspection of JEDEC ID (0x9F) and Status Registers 1/2/3 (0x05/0x35/0x15).
    pub unsafe fn read_jedec_and_status() -> (bool, [u8; 3], u8, u8, u8) {
        let mut id = [0u8; 3];
        let mut sr1 = [0u8; 1];
        let mut sr2 = [0u8; 1];
        let mut sr3 = [0u8; 1];
        unsafe {
            let mut jedec_ok = exec_ip_cmd(Seq::ReadJedecId, 0, Some(&mut id), None)
                && id[0] != 0x00
                && id[0] != 0xFF;
            if !jedec_ok {
                set_rxclksrc(1);
                jedec_ok = exec_ip_cmd(Seq::ReadJedecId, 0, Some(&mut id), None)
                    && id[0] != 0x00
                    && id[0] != 0xFF;
            }
            if !jedec_ok {
                set_rxclksrc_div(0, 3);
                jedec_ok = exec_ip_cmd(Seq::ReadJedecId, 0, Some(&mut id), None)
                    && id[0] != 0x00
                    && id[0] != 0xFF;
            }
            let ok = jedec_ok
                && exec_ip_cmd(Seq::ReadStatus1, 0, Some(&mut sr1), None)
                && exec_ip_cmd(Seq::ReadStatus2, 0, Some(&mut sr2), None)
                && exec_ip_cmd(Seq::ReadStatus3, 0, Some(&mut sr3), None);
            (ok, id, sr1[0], sr2[0], sr3[0])
        }
    }

    pub unsafe fn reboot_to_bootloader() -> ! {
        unsafe {
            core::arch::asm!("cpsid if", options(nomem, nostack));
            disable_mpu_and_caches();
            w32(IOMUXC_SNVS_GPR0, 0x5A5A_5A5A);
            dsb();
            // ~500 ms spin settle so USB host registers disconnect before reset.
            let mut delay = 0u32;
            while delay < 20_000_000 {
                core::hint::spin_loop();
                delay += 1;
            }
            dsb();
            isb();
            let prigroup = r32(SCB_AIRCR) & 0x0700;
            w32(SCB_AIRCR, prigroup | 0x05FA_0004);
            dsb();
            loop {
                core::arch::asm!("wfi");
            }
        }
    }
}
