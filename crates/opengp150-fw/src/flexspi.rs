// SPDX-License-Identifier: GPL-3.0-only
// OpenGP150-FW — Clean-room i.MX RT106x FlexSPI1 (`0x402A_8000`) QuadSPI NOR driver.
// LUT sequences (64 words), IP read/write/erase engine, QE SR2 bit 1 & AMBA XIP mapping extracted from FUN_00026a20 & ROM table 0x00033668.

use crate::hal::{
    dsb, isb, mmio_modify32, mmio_read32, mmio_write32, spin_wait_mask32, CCM_BASE, FLEXSPI1_BASE,
    SCB_CCR, SCB_CCSIDR, SCB_CSSELR, SCB_DCCISW, SCB_ICIALLU,
};

const CCM_CSCMR1: usize = CCM_BASE + 0x1C;
const CCM_CDHIPR: usize = CCM_BASE + 0x48;
const CCM_CCGR6: usize = CCM_BASE + 0x80;

pub const FLASH_TOTAL_SIZE_BYTES: u32 = 16 * 1024 * 1024;
pub const FLASH_SECTOR_SIZE: u32 = 4096;
pub const FLASH_PAGE_SIZE: u32 = 256;

const MCR0: usize = FLEXSPI1_BASE + 0x00;
const MCR2: usize = FLEXSPI1_BASE + 0x08;
const AHBCR: usize = FLEXSPI1_BASE + 0x0C;
const INTEN: usize = FLEXSPI1_BASE + 0x10;
const INTR: usize = FLEXSPI1_BASE + 0x14;
const LUTKEY: usize = FLEXSPI1_BASE + 0x18;
const LUTCR: usize = FLEXSPI1_BASE + 0x1C;
const FLSHA1CR0: usize = FLEXSPI1_BASE + 0x60;
const FLSHA2CR0: usize = FLEXSPI1_BASE + 0x64;
const FLSHB1CR0: usize = FLEXSPI1_BASE + 0x68;
const FLSHB2CR0: usize = FLEXSPI1_BASE + 0x6C;
const FLSHA1CR1: usize = FLEXSPI1_BASE + 0x70;
const FLSHA1CR2: usize = FLEXSPI1_BASE + 0x80;
const IPRXFCR: usize = FLEXSPI1_BASE + 0xB8;
const IPTXFCR: usize = FLEXSPI1_BASE + 0xBC;
const DLLACR: usize = FLEXSPI1_BASE + 0xC0;
const DLLBCR: usize = FLEXSPI1_BASE + 0xC8;
const STS0: usize = FLEXSPI1_BASE + 0xE0;
const STS1: usize = FLEXSPI1_BASE + 0xE4;
const IPCR0: usize = FLEXSPI1_BASE + 0xA0;
const IPCR1: usize = FLEXSPI1_BASE + 0xA4;
const IPCMD: usize = FLEXSPI1_BASE + 0xB0;
const RFDR0: usize = FLEXSPI1_BASE + 0x100;
const TFDR0: usize = FLEXSPI1_BASE + 0x180;
const LUT0: usize = FLEXSPI1_BASE + 0x200;

const LUT_LOCK_KEY: u32 = 0x5AF0_5AF0;

/// LUT sequence indices matching GP-150 64-word FlexSPI1 LUT table (`0x0003_3668`), preserving
/// `Seq 0..=2` for AHB XIP reads and blanking `Seq 5` (`0x31`) & `Seq 7` (`0x60` chip erase) so
/// firmware never modifies flash status registers or erases outside `FLASH_SAVE_BASE`.
#[repr(u8)]
#[derive(Clone, Copy)]
pub enum LutSeq {
    FastReadQuadIo = 2,     // seq 2: 0x6B Quad Output Fast Read (1-1-4, 8 dummy)
    WriteEnable = 3,        // seq 3: 0x06 Write Enable
    ReadStatus1 = 4,        // seq 4: 0x05 Read Status Register 1
    EraseSector4k = 6,      // seq 6: 0x20 4 KB Sector Erase
    PageProgramSingle = 8,  // seq 8: 0x02 Single Page Program
    ReadJedecId = 10,       // seq 10: 0x9F JEDEC ID (3 bytes)
    FastReadSingle = 11,    // seq 11: 0x0B Fast Read (1-1-1, 8 dummy — safe at all clocks & QE states)
    ReadStatus3 = 12,       // seq 12: 0x15 Read Status Register 3 (read-only)
    ReadStatus2 = 14,       // seq 14: 0x35 Read Status Register 2
}

/// Complete 64-word FlexSPI1 LUT table aligned with stock V1.1.1 (`0x0003_3668`).
/// Status-register write (`0x01`, `0x31`, `0x11`) and chip/block erase (`0x60`, `0xC7`, `0xD8`)
/// sequences are intentionally left blank (`0`) so firmware cannot alter protection bits or
/// bulk-erase flash.
#[unsafe(link_section = ".rodata.itcm")]
static GP150_FLEXSPI_LUT: [u32; 64] = [
    // Seq 0 (Standard Read 0x03, AHB slot 0 compatibility)
    0x0818_0403, 0x0000_2404, 0x0000_0000, 0x0000_0000,
    // Seq 1 (Fast Read 0x0B)
    0x0818_040B, 0x2404_3008, 0x0000_0000, 0x0000_0000,
    // Seq 2 (Quad Output Fast Read 0x6B, 1-1-4, 8 dummy)
    0x0818_046B, 0x2604_3208, 0x0000_0000, 0x0000_0000,
    // Seq 3 (Write Enable 0x06)
    0x0000_0406, 0x0000_0000, 0x0000_0000, 0x0000_0000,
    // Seq 4 (Read SR1 0x05)
    0x2404_0405, 0x0000_0000, 0x0000_0000, 0x0000_0000,
    // Seq 5 (unused: NEVER load Write SR2 0x31)
    0x0000_0000, 0x0000_0000, 0x0000_0000, 0x0000_0000,
    // Seq 6 (Sector Erase 4KB 0x20)
    0x0818_0420, 0x0000_0000, 0x0000_0000, 0x0000_0000,
    // Seq 7 (unused: NEVER load Chip Erase 0x60)
    0x0000_0000, 0x0000_0000, 0x0000_0000, 0x0000_0000,
    // Seq 8 (Single Page Program 0x02)
    0x0818_0402, 0x0000_2004, 0x0000_0000, 0x0000_0000,
    // Seq 9 (Quad Page Program 0x32)
    0x0818_0432, 0x0000_2204, 0x0000_0000, 0x0000_0000,
    // Seq 10 (Read JEDEC ID 0x9F)
    0x2404_049F, 0x0000_0000, 0x0000_0000, 0x0000_0000,
    // Seq 11 (Fast Read 0x0B, 1-1-1, 8 dummy — works regardless of QE state & clock speed)
    0x0818_040B, 0x2404_3008, 0x0000_0000, 0x0000_0000,
    // Seq 12 (Read SR3 0x15, read-only)
    0x2404_0415, 0x0000_0000, 0x0000_0000, 0x0000_0000,
    // Seq 13 (Read Unique ID 0x4B)
    0x3020_044B, 0x0000_2408, 0x0000_0000, 0x0000_0000,
    // Seq 14 (Read SR2 0x35)
    0x2404_0435, 0x0000_0000, 0x0000_0000, 0x0000_0000,
    // Seq 15 unused
    0, 0, 0, 0,
];

#[unsafe(link_section = ".text.itcm")]
unsafe fn set_rxclksrc_div(mode: u32, serclkdiv: u32) {
    unsafe {
        mmio_modify32(MCR0, |v| {
            let cleared = v & !((1 << 1) | (0x3 << 4) | (0x7 << 8));
            cleared | ((mode & 0x3) << 4) | ((serclkdiv & 0x7) << 8)
        });
        mmio_modify32(MCR0, |v| v | (1 << 0)); // SWRESET
        let _ = spin_wait_mask32(MCR0, 1 << 0, false, 100_000);
        mmio_modify32(MCR0, |v| v & !(1 << 1));
        let _ = wait_bus_idle();
    }
}

/// Initializes FlexSPI1 cleanly from ITCM at 15 MHz (`PLL3 480 MHz / 8 = 60 MHz`, `SERCLKDIV=3`,
/// `RXCLKSRC=0`) with automatic 7.5 MHz JEDEC fallback, matching the timing margin needed on
/// GP-150 W25Q128JV flash without external DQS. `Seq 5` and `Seq 7` remain strictly blank (`0`)
/// so firmware never writes status registers or bulk-erases flash.
#[unsafe(link_section = ".text.itcm")]
pub unsafe fn init() {
    unsafe {
        // Gate FlexSPI1 root clock off cleanly while switching to PLL3 480 MHz / 8 = 60 MHz.
        // OpenGP150-FW runs strictly out of ITCM + SDRAM (never XIP), so reclocking FlexSPI1 here is safe.
        mmio_modify32(CCM_CCGR6, |v| v & !(3 << 10));
        let _ = spin_wait_mask32(CCM_CDHIPR, 0xFFFF_FFFF, false, 100_000);
        mmio_modify32(CCM_CSCMR1, |v| {
            (v & !((3 << 29) | (7 << 23))) | (1 << 29) | (7 << 23)
        });
        let _ = spin_wait_mask32(CCM_CDHIPR, 0xFFFF_FFFF, false, 100_000);
        mmio_modify32(CCM_CCGR6, |v| v | (3 << 10));

        // Clear MDIS, trigger SWRESET, then set MDIS=1 while reconfiguring LUT/timing/DLL.
        mmio_modify32(MCR0, |v| v & !(1 << 1));
        mmio_modify32(MCR0, |v| v | (1 << 0));
        let _ = spin_wait_mask32(MCR0, 1 << 0, false, 100_000);

        mmio_write32(MCR0, 0xFFFF_8302); // MDIS=1, RXCLKSRC=0 (internal loopback), SERCLKDIV=3 -> 15 MHz SCLK
        mmio_write32(INTEN, 0);
        mmio_write32(INTR, 0xFFFF_FFFF);

        // 16 MiB Flash A1 (0x4000 KiB = 16384 KiB), seq 2 (0x6B) mapped to AHB reads.
        mmio_write32(FLSHA1CR0, 0x4000);
        mmio_write32(FLSHA2CR0, 0);
        mmio_write32(FLSHB1CR0, 0);
        mmio_write32(FLSHB2CR0, 0);
        mmio_write32(FLSHA1CR1, (2 << 16) | (3 << 5) | 3); // CSINTERVAL=2, TCSS=3, TCSH=3
        mmio_write32(FLSHA1CR2, LutSeq::FastReadQuadIo as u32);
        mmio_modify32(MCR2, |v| v | (1 << 11)); // SAMEDEVICEEN
        mmio_modify32(AHBCR, |v| v | (1 << 3) | (1 << 4) | (1 << 5)); // CACHABLE/BUFFERABLE/PREFETCH
        mmio_write32(DLLACR, 0x100);
        mmio_write32(DLLBCR, 0x100);
        mmio_write32(MCR0, 0xFFFF_8300); // MDIS=0

        // Unlock LUT, load 64-word LUT, and re-lock.
        mmio_write32(LUTKEY, LUT_LOCK_KEY);
        mmio_write32(LUTCR, 0x2); // UNLOCK
        for (i, &w) in GP150_FLEXSPI_LUT.iter().enumerate() {
            mmio_write32(LUT0 + i * 4, w);
        }
        mmio_write32(LUTKEY, LUT_LOCK_KEY);
        mmio_write32(LUTCR, 0x1); // LOCK

        mmio_modify32(MCR0, |v| v | (1 << 0)); // SWRESET after LUT/CR setup
        let _ = spin_wait_mask32(MCR0, 1 << 0, false, 100_000);
        mmio_modify32(MCR0, |v| v & !(1 << 1));
        let _ = wait_bus_idle();

        // Verify JEDEC ID (`0x9F`) with internal loopback (`RXCLKSRC=0` only — NEVER `RXCLKSRC=1`,
        // because pad `0x1E8` is GP-150 bit-bang I2C SDA `GPIO3_IO05`); step SCLK down 15 -> 7.5 MHz if needed.
        let mut id = [0u8; 3];
        let ok = exec_ip_cmd(LutSeq::ReadJedecId, 0, Some(&mut id), None)
            && id[0] != 0x00
            && id[0] != 0xFF;
        if !ok {
            set_rxclksrc_div(0, 7);
            let _ = exec_ip_cmd(LutSeq::ReadJedecId, 0, Some(&mut id), None);
        }
    }
}

#[unsafe(link_section = ".text.itcm")]
unsafe fn read_fast_verified(addr: u32, dst: &mut [u8], stepped_down: &mut bool) -> bool {
    unsafe {
        let mut verify_buf = [0u8; 128];
        let len = dst.len();
        if len > verify_buf.len() {
            return false;
        }
        let mut round = 0u8;
        while round < 2 {
            let mut attempt = 0u8;
            while attempt < 4 {
                if exec_ip_cmd(LutSeq::FastReadSingle, addr, Some(dst), None)
                    && exec_ip_cmd(
                        LutSeq::FastReadSingle,
                        addr,
                        Some(&mut verify_buf[..len]),
                        None,
                    )
                {
                    let mut eq = true;
                    let mut i = 0usize;
                    while i < len {
                        if dst[i] != verify_buf[i] {
                            eq = false;
                            break;
                        }
                        i += 1;
                    }
                    if eq {
                        return true;
                    }
                }
                let _ = wait_bus_idle();
                attempt += 1;
            }
            if *stepped_down {
                break;
            }
            // Any read/compare mismatch drops FlexSPI1 to 7.5 MHz (`SERCLKDIV = 7`) and retries.
            set_rxclksrc_div(0, 7);
            *stepped_down = true;
            round += 1;
        }
        false
    }
}

/// Initializes FlexSPI1 from ITCM, reloads the Region `0x62` SDRAM application segment (`s2` -> `0x8000_0000`)
/// directly from SPI NOR flash via 1-bit `0x0B` IP Fast Read (double-read verified against internal-loopback bit-flips),
/// cleans L1 D-Cache to SDRAM, and invalidates L1 I-Cache before `firmware_main()` runs in SDRAM.
/// Returns `FLASH_QE_STATE` code (`1` = QE set, `0` = QE clear, `2` = unknown).
#[unsafe(link_section = ".text.itcm")]
pub unsafe fn reload_sdram_app_from_nor() -> u8 {
    unsafe {
        init();
        let _ = wait_wip_clear();
        let qe_code = match check_quad_enabled_sr2() {
            Some(true) => 1u8,
            Some(false) => 0u8,
            None => 2u8,
        };
        if qe_code != 1 {
            mmio_write32(FLSHA1CR2, LutSeq::FastReadSingle as u32);
            mmio_modify32(MCR0, |v| v | (1 << 0)); // SWRESET
            let _ = spin_wait_mask32(MCR0, 1 << 0, false, 100_000);
            mmio_modify32(MCR0, |v| v & !(1 << 1));
            let _ = wait_bus_idle();
        }

        let mut stepped_down = false;
        let mut hdr = [0u8; 40];
        if read_fast_verified(0x0003_8000, &mut hdr, &mut stepped_down) {
            let mut prefix_ff = true;
            let mut i = 0usize;
            while i < 8 {
                if hdr[i] != 0xFF {
                    prefix_ff = false;
                    break;
                }
                i += 1;
            }
            let s2_off = u32::from_le_bytes([hdr[0x1C], hdr[0x1D], hdr[0x1E], hdr[0x1F]]);
            let s2_len = u32::from_le_bytes([hdr[0x20], hdr[0x21], hdr[0x22], hdr[0x23]]);
            let s2_dst = u32::from_le_bytes([hdr[0x24], hdr[0x25], hdr[0x26], hdr[0x27]]);
            if prefix_ff
                && s2_dst == 0x8000_0000
                && s2_off >= 0x0003_8028
                && s2_len > 0
                && s2_len <= 0x0038_0000
                && (s2_len & 3) == 0
                && s2_off.saturating_add(s2_len) <= 0x0074_0000
            {
                let mut buf = [0u8; 128];
                let mut off = 0u32;
                while off < s2_len {
                    let rem = (s2_len - off) as usize;
                    let chunk_len = if rem < 128 { rem } else { 128 };
                    let mut chunk_ok = false;
                    let mut attempt = 0u8;
                    let mut max_attempts = 4u8;
                    while attempt < max_attempts {
                        if read_fast_verified(s2_off + off, &mut buf[..chunk_len], &mut stepped_down)
                        {
                            let mut w = 0usize;
                            while w * 4 < chunk_len {
                                let base = w * 4;
                                let word = u32::from_le_bytes([
                                    buf[base],
                                    buf[base + 1],
                                    buf[base + 2],
                                    buf[base + 3],
                                ]);
                                core::ptr::write_volatile(
                                    (0x8000_0000usize + off as usize + base) as *mut u32,
                                    word,
                                );
                                w += 1;
                            }
                            dsb();
                            let mut rb_ok = true;
                            let mut rw = 0usize;
                            while rw * 4 < chunk_len {
                                let base = rw * 4;
                                let expected = u32::from_le_bytes([
                                    buf[base],
                                    buf[base + 1],
                                    buf[base + 2],
                                    buf[base + 3],
                                ]);
                                let got = core::ptr::read_volatile(
                                    (0x8000_0000usize + off as usize + base) as *const u32,
                                );
                                if got != expected {
                                    rb_ok = false;
                                    break;
                                }
                                rw += 1;
                            }
                            if rb_ok {
                                chunk_ok = true;
                                break;
                            }
                        }
                        if !stepped_down && attempt + 1 >= max_attempts {
                            set_rxclksrc_div(0, 7);
                            stepped_down = true;
                            max_attempts = 8;
                        }
                        attempt += 1;
                    }
                    if !chunk_ok {
                        break;
                    }
                    off += chunk_len as u32;
                }

                // Clean & invalidate all L1 D-Cache sets/ways only when D-Cache is enabled;
                // issuing DCCISW while D-Cache is disabled/uninitialized evicts garbage into SDRAM.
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
                } else {
                    dsb();
                }

                // Invalidate all L1 I-Cache lines so instruction fetch sees the freshly loaded SDRAM image.
                SCB_ICIALLU.write(0);
                dsb();
                isb();
            }
        }

        qe_code
    }
}

#[inline(always)]
#[unsafe(link_section = ".text.itcm")]
unsafe fn wait_bus_idle() -> bool {
    unsafe {
        spin_wait_mask32(STS0, 0x3, true, 500_000)
    }
}

/// Runs a FlexSPI1 IP command (TX write if `tx_data` provided, RX read if `rx_buf` provided).
/// Masks IRQs strictly during the brief IP FIFO transfer (microseconds) so audio/USB IRQs cannot
/// stall TX/RX watermark polling, while leaving IRQs enabled between `wait_wip_clear()` polls.
#[unsafe(link_section = ".text.itcm")]
unsafe fn exec_ip_cmd(seq: LutSeq, addr: u32, rx_buf: Option<&mut [u8]>, tx_data: Option<&[u8]>) -> bool {
    let primask: u32;
    unsafe {
        core::arch::asm!("mrs {}, primask", "cpsid i", out(reg) primask, options(nomem, nostack));
    }
    let result = unsafe { exec_ip_cmd_inner(seq, addr, rx_buf, tx_data) };
    if (primask & 1) == 0 {
        unsafe { core::arch::asm!("cpsie i", options(nomem, nostack)) };
    }
    result
}

#[unsafe(link_section = ".text.itcm")]
unsafe fn exec_ip_cmd_inner(
    seq: LutSeq,
    addr: u32,
    rx_buf: Option<&mut [u8]>,
    tx_data: Option<&[u8]>,
) -> bool {
    let data_len = rx_buf
        .as_ref()
        .map_or_else(|| tx_data.map_or(0, |t| t.len()), |r| r.len());

    unsafe {
        if !wait_bus_idle() {
            return false;
        }
        mmio_write32(INTR, 0xFFFF); // Clear all stale IP/FIFO status flags before trigger
        mmio_write32(IPRXFCR, 1); // Reset RXWMRK=0 (8B) and flush RX FIFO
        mmio_write32(IPTXFCR, 1); // Reset TXWMRK=0 (8B) and flush TX FIFO

        mmio_write32(IPCR0, addr);
        // `IPCR1[26:24]` (`ISEQNUM`) is `seq_count - 1`: `0` runs 1 sequence.
        // Setting `1 << 24` runs `seq` AND `seq + 1` (e.g. WriteEnable followed by EraseSector4k at IPCR0)!
        mmio_write32(
            IPCR1,
            ((data_len as u32) & 0xFFFF) | (((seq as u32) & 0x0F) << 16),
        );

        // Trigger IP command BEFORE feeding TX FIFO (`stock 0xe2c8 -> 0xe2e2`) so multi-watermark transfers drain cleanly.
        mmio_write32(IPCMD, 1); // TRG

        if let Some(tx) = tx_data {
            let mut offset = 0usize;
            while offset < tx.len() {
                if !spin_wait_mask32(INTR, 1 << 6, true, 100_000) {
                    return false;
                }
                for word_idx in 0..2 {
                    if offset >= tx.len() {
                        break;
                    }
                    let mut w = 0u32;
                    for b in 0..4 {
                        if offset + b < tx.len() {
                            w |= (tx[offset + b] as u32) << (b * 8);
                        }
                    }
                    mmio_write32(TFDR0 + word_idx * 4, w);
                    offset += 4;
                }
                mmio_write32(INTR, 1 << 6); // Clear IPTXWE W1C
            }
        }

        if let Some(rx) = rx_buf {
            let mut offset = 0usize;
            while offset < rx.len() {
                // RXWMRK=0 triggers IPRXWA (bit 5) at >=8 bytes; short reads (<8 B, e.g. SR1/SR2/ID) set IPCMDDONE (bit 0).
                if !spin_wait_mask32(INTR, 1 << 5, true, 16) {
                    let mut got = false;
                    for _ in 0..100_000 {
                        if (mmio_read32(INTR) & ((1 << 5) | 1)) != 0 {
                            got = true;
                            break;
                        }
                        core::hint::spin_loop();
                    }
                    if !got {
                        return false;
                    }
                }
                for word_idx in 0..2 {
                    if offset >= rx.len() {
                        break;
                    }
                    let w = mmio_read32(RFDR0 + word_idx * 4);
                    for b in 0..4 {
                        if offset + b < rx.len() {
                            rx[offset + b] = ((w >> (b * 8)) & 0xFF) as u8;
                        }
                    }
                    offset += 4;
                }
                mmio_write32(INTR, 1 << 5); // Clear IPRXWA W1C
            }
        }

        let ok = spin_wait_mask32(INTR, 1 << 0, true, 500_000); // IPCMDDONE
        let err = (mmio_read32(INTR) & 0x1A) != 0;
        mmio_write32(INTR, 0xFFFF);
        let _ = mmio_read32(STS1);
        ok && !err && wait_bus_idle()
    }
}

#[unsafe(link_section = ".text.itcm")]
pub unsafe fn write_enable() -> bool {
    unsafe { exec_ip_cmd(LutSeq::WriteEnable, 0, None, None) }
}

#[unsafe(link_section = ".text.itcm")]
pub unsafe fn wait_wip_clear() -> bool {
    let mut sr1 = [0u8; 1];
    for _ in 0..200_000 {
        if !unsafe { exec_ip_cmd(LutSeq::ReadStatus1, 0, Some(&mut sr1), None) } {
            return false;
        }
        if (sr1[0] & 0x01) == 0 {
            return true;
        }
    }
    false
}

/// Read-only inspection of Flash Status Register 1 (`0x05`).
#[unsafe(link_section = ".text.itcm")]
pub unsafe fn read_status1() -> Option<u8> {
    let mut sr1 = [0u8; 1];
    if unsafe { exec_ip_cmd(LutSeq::ReadStatus1, 0, Some(&mut sr1), None) } {
        Some(sr1[0])
    } else {
        None
    }
}

/// Read-only inspection of Flash Status Register 2 (`0x35`), returning `Some(qe_set)`
/// without ever writing flash status registers.
#[unsafe(link_section = ".text.itcm")]
pub unsafe fn check_quad_enabled_sr2() -> Option<bool> {
    let mut sr2 = [0u8; 1];
    if unsafe { exec_ip_cmd(LutSeq::ReadStatus2, 0, Some(&mut sr2), None) } {
        Some((sr2[0] & 0x02) != 0)
    } else {
        None
    }
}

/// Read-only inspection of Flash Status Register 3 (`0x15`).
#[unsafe(link_section = ".text.itcm")]
pub unsafe fn read_status3() -> Option<u8> {
    let mut sr3 = [0u8; 1];
    if unsafe { exec_ip_cmd(LutSeq::ReadStatus3, 0, Some(&mut sr3), None) } {
        Some(sr3[0])
    } else {
        None
    }
}

/// Returns `true` if `SR1` block-protect bits (`BP0..BP2/TB/SEC`, mask `0x7C`) or `SR2.CMP`
/// (`0x40`) indicate hardware write-protection is active on SPI NOR flash.
#[unsafe(link_section = ".text.itcm")]
pub unsafe fn is_write_protected() -> bool {
    let sr1_wp = unsafe { read_status1() }.is_some_and(|v| (v & 0x7C) != 0);
    let mut sr2 = [0u8; 1];
    let sr2_cmp = unsafe { exec_ip_cmd(LutSeq::ReadStatus2, 0, Some(&mut sr2), None) }
        && (sr2[0] & 0x40) != 0;
    sr1_wp || sr2_cmp
}

pub unsafe fn read_jedec_id() -> Option<[u8; 3]> {
    let mut id = [0u8; 3];
    if unsafe { exec_ip_cmd(LutSeq::ReadJedecId, 0, Some(&mut id), None) } {
        Some(id)
    } else {
        None
    }
}

/// Read-only 16-byte flash diagnostic snapshot:
/// `[jedec0, jedec1, jedec2, sr1, sr2, sr3, write_protected, qe_set, mcr0_le(4), cscmr1_le(4)]`.
#[unsafe(link_section = ".text.itcm")]
pub unsafe fn flash_diag_bytes() -> [u8; 16] {
    let mut out = [0u8; 16];
    let jedec = unsafe { read_jedec_id() }.unwrap_or([0, 0, 0]);
    let sr1 = unsafe { read_status1() }.unwrap_or(0xFF);
    let mut sr2_buf = [0xFFu8; 1];
    let sr2_ok = unsafe { exec_ip_cmd(LutSeq::ReadStatus2, 0, Some(&mut sr2_buf), None) };
    let sr2 = if sr2_ok { sr2_buf[0] } else { 0xFF };
    let sr3 = unsafe { read_status3() }.unwrap_or(0xFF);
    let wp = (sr1 & 0x7C) != 0 || (sr2_ok && (sr2 & 0x40) != 0);
    let qe = sr2_ok && (sr2 & 0x02) != 0;
    out[0..3].copy_from_slice(&jedec);
    out[3] = sr1;
    out[4] = sr2;
    out[5] = sr3;
    out[6] = u8::from(wp);
    out[7] = u8::from(qe);
    unsafe {
        out[8..12].copy_from_slice(&mmio_read32(MCR0).to_le_bytes());
        out[12..16].copy_from_slice(&mmio_read32(CCM_CSCMR1).to_le_bytes());
    }
    out
}

/// Reads SPI NOR bytes via IP `0x0B` Fast Read (`FastReadSingle`) so readback works reliably across all clocks & QE states.
#[unsafe(link_section = ".text.itcm")]
pub unsafe fn ip_read(flash_offset: u32, dst: &mut [u8]) -> bool {
    for (idx, chunk) in dst.chunks_mut(128).enumerate() {
        let addr = flash_offset + (idx as u32) * 128;
        if !unsafe { exec_ip_cmd(LutSeq::FastReadSingle, addr, Some(chunk), None) } {
            return false;
        }
    }
    true
}

#[unsafe(link_section = ".text.itcm")]
unsafe fn erase_sector_4k_checked(flash_offset: u32, min_base: u32, max_limit: u32) -> bool {
    if flash_offset < min_base
        || (flash_offset & (FLASH_SECTOR_SIZE - 1)) != 0
        || flash_offset.saturating_add(FLASH_SECTOR_SIZE) > max_limit
        || unsafe { is_write_protected() }
    {
        return false;
    }
    unsafe {
        write_enable()
            && exec_ip_cmd(LutSeq::EraseSector4k, flash_offset, None, None)
            && wait_wip_clear()
    }
}

#[unsafe(link_section = ".text.itcm")]
unsafe fn program_page_checked(flash_offset: u32, data: &[u8], min_base: u32, max_limit: u32) -> bool {
    if data.is_empty()
        || data.len() > FLASH_PAGE_SIZE as usize
        || flash_offset < min_base
        || flash_offset.saturating_add(data.len() as u32) > max_limit
        || unsafe { is_write_protected() }
    {
        return false;
    }
    unsafe {
        write_enable()
            && exec_ip_cmd(LutSeq::PageProgramSingle, flash_offset, None, Some(data))
            && wait_wip_clear()
    }
}

/// Erases a 4 KB sector inside the isolated user-settings save region (`FLASH_SAVE_BASE..FLASH_TOTAL_SIZE_BYTES`).
pub unsafe fn erase_sector_4k(flash_offset: u32) -> bool {
    unsafe { erase_sector_4k_checked(flash_offset, FLASH_SAVE_BASE, FLASH_TOTAL_SIZE_BYTES) }
}

/// Programs up to 256 bytes inside the isolated user-settings save region (`FLASH_SAVE_BASE..FLASH_TOTAL_SIZE_BYTES`).
/// Uses 1-bit `0x02` Single Page Program so writes succeed cleanly regardless of `SR2.QE` state.
pub unsafe fn program_page(flash_offset: u32, data: &[u8]) -> bool {
    unsafe { program_page_checked(flash_offset, data, FLASH_SAVE_BASE, FLASH_TOTAL_SIZE_BYTES) }
}

/// Active application flash region (`0x0003_8000..0x0020_0000`).
/// Strictly preserves the stock bootloader/FCB (`0x0000_0000..0x0003_7FFF`) and stock FX/preset partitions (`0x0074_0000+`).
pub const FLASH_OTA_APP_BASE: u32 = 0x0003_8000;
pub const FLASH_OTA_APP_LIMIT: u32 = 0x0020_0000;

/// Erases, programs, and readback-verifies one 4 KB sector in the active OTA app flash region
/// (`0x0003_8000..0x0020_0000`) strictly from ITCM, retrying up to 3 times on verification mismatch.
#[unsafe(link_section = ".text.itcm")]
pub unsafe fn ota_program_sector_4k_verified(flash_offset: u32, sector_data: &[u8]) -> bool {
    if sector_data.is_empty()
        || sector_data.len() > FLASH_SECTOR_SIZE as usize
        || flash_offset < FLASH_OTA_APP_BASE
        || flash_offset.saturating_add(FLASH_SECTOR_SIZE) > FLASH_OTA_APP_LIMIT
        || (flash_offset & (FLASH_SECTOR_SIZE - 1)) != 0
        || unsafe { is_write_protected() }
    {
        return false;
    }

    let mut page_buf = [0xFFu8; FLASH_PAGE_SIZE as usize];
    for _attempt in 0..3 {
        if !unsafe { erase_sector_4k_checked(flash_offset, FLASH_OTA_APP_BASE, FLASH_OTA_APP_LIMIT) } {
            continue;
        }
        let mut prog_ok = true;
        for (p_idx, chunk) in sector_data.chunks(FLASH_PAGE_SIZE as usize).enumerate() {
            let p_addr = flash_offset + (p_idx as u32) * FLASH_PAGE_SIZE;
            page_buf.fill(0xFF);
            page_buf[..chunk.len()].copy_from_slice(chunk);
            if !unsafe {
                program_page_checked(
                    p_addr,
                    &page_buf[..chunk.len()],
                    FLASH_OTA_APP_BASE,
                    FLASH_OTA_APP_LIMIT,
                )
            } {
                prog_ok = false;
                break;
            }
        }
        if prog_ok && unsafe { verify_span_ip(flash_offset, sector_data) } {
            unsafe {
                SCB_ICIALLU.write(0);
                dsb();
                isb();
            }
            return true;
        }
    }
    false
}

/// Non-colliding OpenGP150 settings & preset persistence region at 15 MiB (`0x00F0_0000..0x00FA_3000`).
/// Leaves stock GP-150 partitions (`0x74_0000..0xB4_C000`) and bootloader (`0x00_0000..0x03_8000`) untouched.
/// - `0x00F0_0000..0x00F0_1000`: Globals (`OGG1`)
/// - `0x00F0_1000..0x00F6_5000`: Presets P001..P099 (`OGP1`)
/// - `0x00F6_8000..0x00F7_0000`: Cab IR 1..8 (`OGC1`)
/// - `0x00F7_0000..0x00F8_E000`: NAM 1..10 (`OGN1`)
/// - `0x00F9_0000..0x00F9_2000`: Cab IR 9..10 (`OGC1`)
/// - `0x00F9_4000..0x00FA_3000`: NAM 11..15 (`OGN1`, +5 slots × 12 KiB)
pub const FLASH_SAVE_BASE: u32 = 0x00F0_0000;
const SAVE_MAGIC_GLOBAL: [u8; 4] = *b"OGG1";
const SAVE_MAGIC_PRESET: [u8; 4] = *b"OGP1";
const SAVE_MAGIC_CAB: [u8; 4] = *b"OGC1";
const SAVE_MAGIC_NAM: [u8; 4] = *b"OGN1";

/// Idles and resets FlexSPI1 cleanly into standard Seq 0 (`0x03`) AHB read mode (ITCM-resident) before SoC reset.
#[unsafe(link_section = ".text.itcm")]
pub unsafe fn prepare_for_soc_reset() {
    unsafe {
        let _ = wait_wip_clear();
        let _ = wait_bus_idle();
        mmio_write32(INTR, 0xFFFF_FFFF);
        mmio_write32(IPRXFCR, 1);
        mmio_write32(IPTXFCR, 1);
        // Restore pre-Step-8 AHB read sequence based on QE bit while keeping WIP=0 & idle waits.
        let a1_seq = if check_quad_enabled_sr2() == Some(true) {
            LutSeq::FastReadQuadIo as u32
        } else {
            LutSeq::FastReadSingle as u32
        };
        mmio_write32(FLSHA1CR2, a1_seq);
        mmio_modify32(MCR0, |v| (v & !(1 << 1)) | (1 << 0)); // Clear MDIS, trigger SWRESET
        let _ = spin_wait_mask32(MCR0, 1 << 0, false, 100_000);
        mmio_modify32(MCR0, |v| v & !(1 << 1));
        let _ = wait_bus_idle();
    }
}

#[unsafe(link_section = ".text.itcm")]
pub(crate) unsafe fn verify_span_ip(flash_offset: u32, expected: &[u8]) -> bool {
    let mut buf = [0u8; 128];
    for (idx, chunk) in expected.chunks(128).enumerate() {
        let addr = flash_offset + (idx as u32) * 128;
        if !unsafe { ip_read(addr, &mut buf[..chunk.len()]) } || &buf[..chunk.len()] != chunk {
            return false;
        }
    }
    true
}

unsafe fn verify_cab_taps_pair_ip(flash_offset: u32, taps_l: &[i16], taps_r: &[i16]) -> bool {
    let mut buf = [0u8; 128];
    let total = taps_l.len() + taps_r.len();
    let tap_at = |i: usize| -> i16 {
        if i < taps_l.len() { taps_l[i] } else { taps_r[i - taps_l.len()] }
    };
    let mut off = 0usize;
    while off < total {
        let count = (total - off).min(64);
        let blen = count * 2;
        let addr = flash_offset + (off as u32) * 2;
        if !unsafe { ip_read(addr, &mut buf[..blen]) } {
            return false;
        }
        for i in 0..count {
            if buf[i * 2..i * 2 + 2] != tap_at(off + i).to_le_bytes() {
                return false;
            }
        }
        off += count;
    }
    true
}

unsafe fn program_span(flash_offset: u32, data: &[u8]) -> bool {
    for (idx, page) in data.chunks(FLASH_PAGE_SIZE as usize).enumerate() {
        let addr = flash_offset + (idx as u32) * FLASH_PAGE_SIZE;
        if !unsafe { program_page(addr, page) } {
            return false;
        }
    }
    true
}

/// Persists `active_slot`, global settings (`<= 156 B`, split around `OWBX` at `64..144`), and optional `OWBX` Whitebox spec (`80 B`) at `0x00F0_0000`,
/// preserving any existing `CustomLcdLayout` stored at `0x00F0_0100`.
#[allow(dead_code)]
pub unsafe fn save_globals_with_whitebox_to_flash(
    active_slot: u16,
    global_bytes: &[u8],
    whitebox_bytes: Option<&[u8]>,
) -> bool {
    unsafe { save_globals_full_to_flash(active_slot, global_bytes, whitebox_bytes, None) }
}

/// Persists `active_slot`, global settings (`<= 156 B`), optional `OWBX` Whitebox (`80 B`) at `FLASH_SAVE_BASE` (`0x00F0_0000`),
/// and optional single-screen `CustomLcdLayout` (`0x00F0_0100`).
#[allow(dead_code)]
#[inline(never)]
pub unsafe fn save_globals_full_to_flash(
    active_slot: u16,
    global_bytes: &[u8],
    whitebox_bytes: Option<&[u8]>,
    custom_lcd: Option<&[u8]>,
) -> bool {
    let mut screens = [[0u8; opengp150_core::CUSTOM_LCD_WIRE_LEN]; opengp150_core::CUSTOM_LCD_SCREEN_COUNT];
    let has_s0 = if let Some(lcd) = custom_lcd {
        if let Some(decoded) = opengp150_core::CustomLcdLayout::decode(lcd) {
            decoded.encode(&mut screens[0]);
            true
        } else {
            false
        }
    } else {
        false
    };
    if has_s0 {
        // Preserve existing Screens 1..2 if valid in flash before erasing sector.
        for sid in 1..opengp150_core::CUSTOM_LCD_SCREEN_COUNT {
            let mut page = [0u8; 256];
            if unsafe { ip_read(FLASH_SAVE_BASE + ((sid as u32 + 1) * 256), &mut page) }
                && let Some(dec) = opengp150_core::CustomLcdLayout::decode(&page[..opengp150_core::CUSTOM_LCD_WIRE_LEN])
            {
                dec.encode(&mut screens[sid]);
            }
        }
        unsafe { save_globals_with_lcd_screens_to_flash(active_slot, global_bytes, whitebox_bytes, Some(&screens)) }
    } else {
        unsafe { save_globals_with_lcd_screens_to_flash(active_slot, global_bytes, whitebox_bytes, None) }
    }
}

/// Persists `active_slot`, global settings (`<= 156 B`), optional `OWBX` Whitebox (`80 B`) at `0x00F0_0000`,
/// and all 3 `OGL2` `CustomLcdLayout` screens atomically inside the same 4 KB sector (`0x00F0_0100..0x00F0_03FF`).
/// ZERO new flash sectors and ZERO SPI NOR status register writes.
#[inline(never)]
pub unsafe fn save_globals_with_lcd_screens_to_flash(
    active_slot: u16,
    global_bytes: &[u8],
    whitebox_bytes: Option<&[u8]>,
    custom_screens: Option<&[[u8; opengp150_core::CUSTOM_LCD_WIRE_LEN]; opengp150_core::CUSTOM_LCD_SCREEN_COUNT]>,
) -> bool {
    let len = global_bytes.len();
    if len > 156 {
        return false;
    }
    let mut buf = [0u8; 256];
    buf[0..4].copy_from_slice(&SAVE_MAGIC_GLOBAL);
    buf[4..6].copy_from_slice(&active_slot.to_le_bytes());
    buf[6..8].copy_from_slice(&(len as u16).to_le_bytes());
    let first = len.min(56);
    buf[8..8 + first].copy_from_slice(&global_bytes[..first]);
    if len > 56 {
        let rest = len - 56;
        buf[144..144 + rest].copy_from_slice(&global_bytes[56..]);
    }
    if let Some(wb) = whitebox_bytes
        && wb.len() == opengp150_core::whitebox::OWBX_WIRE_LEN
    {
        buf[64..64 + wb.len()].copy_from_slice(wb);
    }
    let crc = opengp150_core::crc16_modbus(&buf[0..254]);
    buf[254..256].copy_from_slice(&crc.to_le_bytes());

    let mut lcd_pages = [[0u8; 256]; opengp150_core::CUSTOM_LCD_SCREEN_COUNT];
    let mut has_page = [false; opengp150_core::CUSTOM_LCD_SCREEN_COUNT];
    for sid in 0..opengp150_core::CUSTOM_LCD_SCREEN_COUNT {
        if let Some(sc) = custom_screens {
            let src = &sc[sid];
            if &src[0..4] == &opengp150_core::CUSTOM_LCD_MAGIC {
                lcd_pages[sid][..opengp150_core::CUSTOM_LCD_WIRE_LEN].copy_from_slice(src);
                has_page[sid] = true;
            }
        } else if unsafe { ip_read(FLASH_SAVE_BASE + ((sid as u32 + 1) * 256), &mut lcd_pages[sid]) }
            && (lcd_pages[sid][0..4] == opengp150_core::CUSTOM_LCD_MAGIC
                || lcd_pages[sid][0..4] == opengp150_core::CUSTOM_LCD_MAGIC_V1)
        {
            has_page[sid] = true;
        }
    }

    for _attempt in 0..2 {
        let ok0 = unsafe {
            erase_sector_4k(FLASH_SAVE_BASE)
                && program_span(FLASH_SAVE_BASE, &buf)
                && verify_span_ip(FLASH_SAVE_BASE, &buf)
        };
        if !ok0 {
            continue;
        }
        let mut all_ok = true;
        for sid in 0..opengp150_core::CUSTOM_LCD_SCREEN_COUNT {
            if has_page[sid] {
                let addr = FLASH_SAVE_BASE + ((sid as u32 + 1) * 256);
                if !unsafe { program_span(addr, &lcd_pages[sid]) && verify_span_ip(addr, &lcd_pages[sid]) } {
                    all_ok = false;
                    break;
                }
            }
        }
        if all_ok {
            return true;
        }
    }
    false
}

/// Loads persisted `(active_slot, global_len)`, global settings (`21..=156 B`), and optional `OWBX` Whitebox bytes from `0x00F0_0000`.
#[allow(dead_code)]
pub unsafe fn load_globals_with_whitebox_from_flash(
    global_bytes: &mut [u8],
    whitebox_out: Option<&mut [u8; opengp150_core::whitebox::OWBX_WIRE_LEN]>,
) -> Option<(u16, usize)> {
    unsafe { load_globals_with_lcd_screens_from_flash(global_bytes, whitebox_out, None) }
}

/// Loads persisted `(active_slot, global_len)`, global settings, optional `OWBX` Whitebox (`0x00F0_0000`),
/// and optional Screen 0 `CustomLcdLayout` (`0x00F0_0100`, auto-migrating legacy `OGL1`).
#[allow(dead_code)]
#[inline(never)]
pub unsafe fn load_globals_full_from_flash(
    global_bytes: &mut [u8],
    whitebox_out: Option<&mut [u8; opengp150_core::whitebox::OWBX_WIRE_LEN]>,
    custom_lcd_out: Option<&mut [u8; opengp150_core::CUSTOM_LCD_WIRE_LEN]>,
) -> Option<(u16, usize)> {
    let mut screens = [[0u8; opengp150_core::CUSTOM_LCD_WIRE_LEN]; opengp150_core::CUSTOM_LCD_SCREEN_COUNT];
    let res = unsafe {
        load_globals_with_lcd_screens_from_flash(
            global_bytes,
            whitebox_out,
            if custom_lcd_out.is_some() { Some(&mut screens) } else { None },
        )
    };
    if let Some(dst) = custom_lcd_out {
        *dst = screens[0];
    }
    res
}

/// Loads persisted `(active_slot, global_len)`, global settings, optional `OWBX` Whitebox (`0x00F0_0000`),
/// and all 3 `OGL2` `CustomLcdLayout` screens (`0x00F0_0100..0x00F0_03FF`, auto-migrating legacy `OGL1` at `0x00F0_0100`).
#[inline(never)]
pub unsafe fn load_globals_with_lcd_screens_from_flash(
    global_bytes: &mut [u8],
    whitebox_out: Option<&mut [u8; opengp150_core::whitebox::OWBX_WIRE_LEN]>,
    custom_screens_out: Option<&mut [[u8; opengp150_core::CUSTOM_LCD_WIRE_LEN]; opengp150_core::CUSTOM_LCD_SCREEN_COUNT]>,
) -> Option<(u16, usize)> {
    let mut buf = [0u8; 256];
    if !unsafe { ip_read(FLASH_SAVE_BASE, &mut buf) } {
        return None;
    }
    if buf[0..4] != SAVE_MAGIC_GLOBAL {
        return None;
    }
    let expected = u16::from_le_bytes([buf[254], buf[255]]);
    if opengp150_core::crc16_modbus(&buf[0..254]) != expected {
        return None;
    }
    let len = u16::from_le_bytes([buf[6], buf[7]]) as usize;
    if !(21..=156).contains(&len) || len > global_bytes.len() {
        return None;
    }
    global_bytes.fill(0);
    let first = len.min(56);
    global_bytes[..first].copy_from_slice(&buf[8..8 + first]);
    if len > 56 {
        let rest = len - 56;
        global_bytes[56..len].copy_from_slice(&buf[144..144 + rest]);
    }
    if let Some(wb_dst) = whitebox_out
        && buf[64..68] == opengp150_core::whitebox::OWBX_MAGIC
    {
        wb_dst.copy_from_slice(&buf[64..64 + opengp150_core::whitebox::OWBX_WIRE_LEN]);
    }
    if let Some(screens_dst) = custom_screens_out {
        let mut lcd_page = [0u8; 256];
        for sid in 0..opengp150_core::CUSTOM_LCD_SCREEN_COUNT {
            let addr = FLASH_SAVE_BASE + ((sid as u32 + 1) * 256);
            if unsafe { ip_read(addr, &mut lcd_page) } {
                // Accept both OGL2 (252 B) and legacy OGL1 (223 B on screen 0) cleanly!
                let decoded = opengp150_core::CustomLcdLayout::decode(
                    &lcd_page[..opengp150_core::CUSTOM_LCD_WIRE_LEN],
                )
                .or_else(|| {
                    if sid == 0 {
                        opengp150_core::CustomLcdLayout::decode(
                            &lcd_page[..opengp150_core::CUSTOM_LCD_V1_WIRE_LEN],
                        )
                    } else {
                        None
                    }
                });
                if let Some(layout) = decoded {
                    layout.encode(&mut screens_dst[sid]);
                }
            }
        }
    }
    Some((u16::from_le_bytes([buf[4], buf[5]]), len))
}

/// Persists preset bank slot (`1..=99`), control map, and optional `PresetMidiConfig` (`<= 512 B`)
/// in dedicated 4 KB sector `0x00F0_1000 + slot*4K`.
pub unsafe fn save_preset_with_midi_and_scenes_to_flash(
    bank_idx: usize,
    preset: &[u8],
    ctrl_map: &[u8],
    midi_cfg: Option<&[u8]>,
    scenes: Option<&[u8]>,
) -> bool {
    if bank_idx < opengp150_core::PRESET_SLOT_MIN as usize
        || bank_idx > opengp150_core::PRESET_SLOT_MAX as usize
        || preset.len() > 2048
        || ctrl_map.len() > 512
        || midi_cfg.is_some_and(|m| m.len() > 512)
        || scenes.is_some_and(|s| s.len() > 768)
    {
        return false;
    }
    let sec_addr = FLASH_SAVE_BASE + ((bank_idx as u32 + 1) * FLASH_SECTOR_SIZE);
    let mut page_hdr = [0u8; 256];
    page_hdr[0..4].copy_from_slice(&SAVE_MAGIC_PRESET);
    page_hdr[4..6].copy_from_slice(&(preset.len() as u16).to_le_bytes());
    page_hdr[6..8].copy_from_slice(&(ctrl_map.len() as u16).to_le_bytes());
    let mut crc = opengp150_core::crc16_modbus(&page_hdr[0..8]);
    // Fold preset & ctrl_map CRCs together (kept identical to legacy 3-arg format so legacy loaders match)
    crc ^= opengp150_core::crc16_modbus(preset);
    crc = crc.rotate_left(5) ^ opengp150_core::crc16_modbus(ctrl_map);
    page_hdr[8..10].copy_from_slice(&crc.to_le_bytes());

    for _attempt in 0..2 {
        let mut ok = unsafe {
            erase_sector_4k(sec_addr)
                && program_span(sec_addr, &page_hdr)
                && program_span(sec_addr + 256, preset)
                && program_span(sec_addr + 256 + 2048, ctrl_map)
                && verify_span_ip(sec_addr, &page_hdr[..16])
                && verify_span_ip(sec_addr + 256, preset)
                && verify_span_ip(sec_addr + 256 + 2048, ctrl_map)
        };
        if ok && let Some(m) = midi_cfg {
            ok = unsafe {
                program_span(sec_addr + 256 + 2048 + 512, m)
                    && verify_span_ip(sec_addr + 256 + 2048 + 512, m)
            };
        }
        if ok && let Some(sc) = scenes {
            ok = unsafe {
                program_span(sec_addr + 256 + 2048 + 512 + 512, sc)
                    && verify_span_ip(sec_addr + 256 + 2048 + 512 + 512, sc)
            };
        }
        if ok {
            return true;
        }
    }
    false
}

/// Loads persisted preset, control map, and optional self-CRC-checked `PresetMidiConfig` for `bank_idx` (`1..=99`).
pub unsafe fn load_preset_with_midi_and_scenes_from_flash(
    bank_idx: usize,
    preset: &mut [u8],
    ctrl_map: &mut [u8],
    ctrl_len_out: &mut usize,
    midi_cfg_out: Option<&mut [u8]>,
    scenes_out: Option<&mut [u8]>,
) -> bool {
    *ctrl_len_out = 0;
    if bank_idx < opengp150_core::PRESET_SLOT_MIN as usize
        || bank_idx > opengp150_core::PRESET_SLOT_MAX as usize
    {
        return false;
    }
    let sec_addr = FLASH_SAVE_BASE + ((bank_idx as u32 + 1) * FLASH_SECTOR_SIZE);
    let mut page_hdr = [0u8; 16];
    if !unsafe { ip_read(sec_addr, &mut page_hdr) } || page_hdr[0..4] != SAVE_MAGIC_PRESET {
        return false;
    }
    let plen = u16::from_le_bytes([page_hdr[4], page_hdr[5]]) as usize;
    let clen = u16::from_le_bytes([page_hdr[6], page_hdr[7]]) as usize;
    if plen != preset.len() || !(24..=ctrl_map.len()).contains(&clen) || plen > 2048 || clen > 512 {
        return false;
    }
    if !unsafe { ip_read(sec_addr + 256, preset) } {
        return false;
    }
    ctrl_map.fill(0);
    if !unsafe { ip_read(sec_addr + 256 + 2048, &mut ctrl_map[..clen]) } {
        return false;
    }
    let expected = u16::from_le_bytes([page_hdr[8], page_hdr[9]]);
    let mut crc = opengp150_core::crc16_modbus(&page_hdr[0..8]);
    crc ^= opengp150_core::crc16_modbus(preset);
    crc = crc.rotate_left(5) ^ opengp150_core::crc16_modbus(&ctrl_map[..clen]);
    if crc != expected {
        return false;
    }
    *ctrl_len_out = clen;
    if let Some(m_out) = midi_cfg_out
        && m_out.len() <= 512
        && !unsafe { ip_read(sec_addr + 256 + 2048 + 512, m_out) }
    {
        m_out.fill(0);
    }
    if let Some(sc_out) = scenes_out
        && sc_out.len() <= 768
        && !unsafe { ip_read(sec_addr + 256 + 2048 + 512 + 512, sc_out) }
    {
        sc_out.fill(0);
    }
    true
}

/// Persists user Cab IR bank slot (`0..CAB_IR_BANK`, mono or `STIR` stereo) into dedicated 4 KB sector (`cab_slot_flash_addr`).
pub unsafe fn save_cab_slot_to_flash(
    bank_idx: usize,
    name: &[u8; 16],
    long_name: &[u8; opengp150_core::SLOT_LONG_NAME_LEN],
    taps: &[i16],
    taps_r: Option<&[i16]>,
) -> bool {
    let Some(sec_addr) = opengp150_core::cab_slot_flash_addr(bank_idx) else {
        return false;
    };
    let (n, tr_slice, stereo_flag) = match taps_r {
        Some(tr) => {
            let n = taps.len().min(tr.len());
            if n == 0 || n > opengp150_core::CAB_STEREO_IR_TAPS {
                return false;
            }
            (n, &tr[..n], 1u8)
        }
        None => {
            let n = taps.len();
            if n == 0 || n > opengp150_core::CAB_IR_BANK_TAPS {
                return false;
            }
            (n, &[][..], 0u8)
        }
    };
    let tl_slice = &taps[..n];
    let mut page_hdr = [0u8; 256];
    page_hdr[0..4].copy_from_slice(&SAVE_MAGIC_CAB);
    page_hdr[4..6].copy_from_slice(&(n as u16).to_le_bytes());
    page_hdr[8..24].copy_from_slice(name);
    page_hdr[24] = stereo_flag;
    page_hdr[28..32].copy_from_slice(b"NM48");
    page_hdr[32..80].copy_from_slice(long_name);
    let mut crc = opengp150_core::crc16_modbus(&page_hdr[0..6]) ^ opengp150_core::crc16_modbus(name);
    if stereo_flag != 0 {
        crc ^= 0x5354;
    }
    for &t in tl_slice {
        crc = update_crc16(crc, &t.to_le_bytes());
    }
    for &t in tr_slice {
        crc = update_crc16(crc, &t.to_le_bytes());
    }
    page_hdr[6..8].copy_from_slice(&crc.to_le_bytes());

    let total_taps = tl_slice.len() + tr_slice.len();
    let tap_at = |i: usize| -> i16 {
        if i < tl_slice.len() { tl_slice[i] } else { tr_slice[i - tl_slice.len()] }
    };

    for _attempt in 0..2 {
        if !unsafe { erase_sector_4k(sec_addr) && program_span(sec_addr, &page_hdr) } {
            continue;
        }
        let mut page = [0u8; FLASH_PAGE_SIZE as usize];
        let mut prog_ok = true;
        let mut off = 0usize;
        let mut p_idx = 0u32;
        while off < total_taps {
            let count = (total_taps - off).min(128);
            let byte_len = count * 2;
            for i in 0..count {
                page[i * 2..i * 2 + 2].copy_from_slice(&tap_at(off + i).to_le_bytes());
            }
            let addr = sec_addr + 256 + p_idx * FLASH_PAGE_SIZE;
            if !unsafe { program_page(addr, &page[..byte_len]) } {
                prog_ok = false;
                break;
            }
            off += count;
            p_idx += 1;
        }
        if prog_ok
            && unsafe { verify_span_ip(sec_addr, &page_hdr[..80]) }
            && unsafe { verify_cab_taps_pair_ip(sec_addr + 256, tl_slice, tr_slice) }
        {
            return true;
        }
    }
    false
}

/// Loads user Cab IR bank slot (`0..CAB_IR_BANK`, mono or stereo) into `name`, `long_name`, `taps_out`,
/// and optional `taps_r_out`, returning `(tap_count, is_stereo)` (`tap_count == 0` if empty/invalid).
pub unsafe fn load_cab_slot_from_flash(
    bank_idx: usize,
    name: &mut [u8; 16],
    long_name: &mut [u8; opengp150_core::SLOT_LONG_NAME_LEN],
    taps_out: &mut [i16],
    taps_r_out: Option<&mut [i16]>,
) -> (usize, bool) {
    let Some(sec_addr) = opengp150_core::cab_slot_flash_addr(bank_idx) else {
        return (0, false);
    };
    let mut page_hdr = [0u8; 80];
    if !unsafe { ip_read(sec_addr, &mut page_hdr) } || page_hdr[0..4] != SAVE_MAGIC_CAB {
        return (0, false);
    }
    let tap_count = u16::from_le_bytes([page_hdr[4], page_hdr[5]]) as usize;
    let is_stereo = page_hdr[24] == 1;
    let max_taps = if is_stereo {
        opengp150_core::CAB_STEREO_IR_TAPS
    } else {
        opengp150_core::CAB_IR_BANK_TAPS
    };
    if tap_count == 0 || tap_count > taps_out.len() || tap_count > max_taps {
        return (0, false);
    }
    if is_stereo && taps_r_out.as_ref().is_none_or(|r| r.len() < tap_count) {
        return (0, false);
    }
    let expected = u16::from_le_bytes([page_hdr[6], page_hdr[7]]);
    name.copy_from_slice(&page_hdr[8..24]);
    if &page_hdr[28..32] == b"NM48" {
        long_name.copy_from_slice(&page_hdr[32..80]);
    } else {
        opengp150_core::sanitize_model_display_name(name, long_name);
    }
    let mut crc = opengp150_core::crc16_modbus(&page_hdr[0..6]) ^ opengp150_core::crc16_modbus(name);
    if is_stereo {
        crc ^= 0x5354;
    }
    let total_taps = if is_stereo { tap_count * 2 } else { tap_count };
    let mut page = [0u8; FLASH_PAGE_SIZE as usize];
    let mut r_opt = taps_r_out;
    let mut off = 0usize;
    let mut p_idx = 0u32;
    while off < total_taps {
        let count = (total_taps - off).min(128);
        let byte_len = count * 2;
        let addr = sec_addr + 256 + p_idx * FLASH_PAGE_SIZE;
        if !unsafe { ip_read(addr, &mut page[..byte_len]) } {
            return (0, false);
        }
        crc = update_crc16(crc, &page[..byte_len]);
        for i in 0..count {
            let val = i16::from_le_bytes([page[i * 2], page[i * 2 + 1]]);
            let idx = off + i;
            if idx < tap_count {
                taps_out[idx] = val;
            } else if let Some(r_slice) = r_opt.as_deref_mut() {
                r_slice[idx - tap_count] = val;
            }
        }
        off += count;
        p_idx += 1;
    }
    if crc == expected { (tap_count, is_stereo) } else { (0, false) }
}

fn update_crc16(mut crc: u16, bytes: &[u8]) -> u16 {
    for &b in bytes {
        crc ^= b as u16;
        for _ in 0..8 {
            crc = if (crc & 1) != 0 { (crc >> 1) ^ 0xA001 } else { crc >> 1 };
        }
    }
    crc
}

/// Persists one 4 KB sector (`step` in `0..=2`) of a NAM bank slot so BLE/USB LPSPI keeps servicing
/// between sector erases without stalling.
pub unsafe fn save_nam_slot_sector_step(
    bank_idx: usize,
    step: usize,
    name: &[u8; 16],
    long_name: &[u8; opengp150_core::SLOT_LONG_NAME_LEN],
    opnm: &[u8],
) -> bool {
    let Some(base_addr) = opengp150_core::nam_slot_flash_addr(bank_idx) else {
        return false;
    };
    if opnm.len() != opengp150_core::nam::OPNM_WIRE_LEN {
        return false;
    }
    let split = (FLASH_SECTOR_SIZE as usize) - 256; // 3840 B in sector 0, remainder in sector 1
    match step {
        0 => {
            let mut page_hdr = [0u8; 256];
            page_hdr[0..4].copy_from_slice(&SAVE_MAGIC_NAM);
            page_hdr[4..6].copy_from_slice(&(opnm.len() as u16).to_le_bytes());
            page_hdr[8..24].copy_from_slice(name);
            page_hdr[28..32].copy_from_slice(b"NM48");
            page_hdr[32..80].copy_from_slice(long_name);
            let crc = opengp150_core::crc16_modbus(&page_hdr[0..6])
                ^ opengp150_core::crc16_modbus(name)
                ^ opengp150_core::crc16_modbus(opnm);
            page_hdr[6..8].copy_from_slice(&crc.to_le_bytes());

            for _attempt in 0..2 {
                if unsafe {
                    erase_sector_4k(base_addr)
                        && program_span(base_addr, &page_hdr)
                        && program_span(base_addr + 256, &opnm[..split])
                        && verify_span_ip(base_addr, &page_hdr[..80])
                        && verify_span_ip(base_addr + 256, &opnm[..split])
                } {
                    return true;
                }
            }
            false
        }
        1 => {
            let sec1 = base_addr + FLASH_SECTOR_SIZE;
            for _attempt in 0..2 {
                if unsafe {
                    erase_sector_4k(sec1)
                        && program_span(sec1, &opnm[split..])
                        && verify_span_ip(sec1, &opnm[split..])
                } {
                    return true;
                }
            }
            false
        }
        2 => unsafe { erase_sector_4k(base_addr + 2 * FLASH_SECTOR_SIZE) },
        _ => false,
    }
}

/// Persists user NAM bank slot (`0..NAM_BANK`) across 3 x 4 KB sectors (`nam_slot_flash_addr`).
pub unsafe fn save_nam_slot_to_flash(
    bank_idx: usize,
    name: &[u8; 16],
    long_name: &[u8; opengp150_core::SLOT_LONG_NAME_LEN],
    opnm: &[u8],
) -> bool {
    let Some(base_addr) = opengp150_core::nam_slot_flash_addr(bank_idx) else {
        return false;
    };
    if opnm.len() != opengp150_core::nam::OPNM_WIRE_LEN {
        return false;
    }
    let mut page_hdr = [0u8; 256];
    page_hdr[0..4].copy_from_slice(&SAVE_MAGIC_NAM);
    page_hdr[4..6].copy_from_slice(&(opnm.len() as u16).to_le_bytes());
    page_hdr[8..24].copy_from_slice(name);
    page_hdr[28..32].copy_from_slice(b"NM48");
    page_hdr[32..80].copy_from_slice(long_name);
    let crc = opengp150_core::crc16_modbus(&page_hdr[0..6])
        ^ opengp150_core::crc16_modbus(name)
        ^ opengp150_core::crc16_modbus(opnm);
    page_hdr[6..8].copy_from_slice(&crc.to_le_bytes());

    for _attempt in 0..2 {
        let ok = unsafe {
            erase_sector_4k(base_addr)
                && erase_sector_4k(base_addr + FLASH_SECTOR_SIZE)
                && erase_sector_4k(base_addr + 2 * FLASH_SECTOR_SIZE)
                && program_span(base_addr, &page_hdr)
                && program_span(base_addr + 256, opnm)
                && verify_span_ip(base_addr, &page_hdr[..80])
                && verify_span_ip(base_addr + 256, opnm)
        };
        if ok {
            return true;
        }
    }
    false
}

/// Loads user NAM bank slot (`0..NAM_BANK`) from NOR flash into `name`, `long_name`, and `opnm_out` if CRC matches.
pub unsafe fn load_nam_slot_from_flash(
    bank_idx: usize,
    name: &mut [u8; 16],
    long_name: &mut [u8; opengp150_core::SLOT_LONG_NAME_LEN],
    opnm_out: &mut [u8],
) -> bool {
    let Some(base_addr) = opengp150_core::nam_slot_flash_addr(bank_idx) else {
        return false;
    };
    if opnm_out.len() != opengp150_core::nam::OPNM_WIRE_LEN {
        return false;
    }
    let mut page_hdr = [0u8; 80];
    if !unsafe { ip_read(base_addr, &mut page_hdr) } || page_hdr[0..4] != SAVE_MAGIC_NAM {
        return false;
    }
    let len = u16::from_le_bytes([page_hdr[4], page_hdr[5]]) as usize;
    if len != opnm_out.len() {
        return false;
    }
    let expected = u16::from_le_bytes([page_hdr[6], page_hdr[7]]);
    name.copy_from_slice(&page_hdr[8..24]);
    if &page_hdr[28..32] == b"NM48" {
        long_name.copy_from_slice(&page_hdr[32..80]);
    } else {
        opengp150_core::sanitize_model_display_name(name, long_name);
    }
    if !unsafe { ip_read(base_addr + 256, opnm_out) } {
        return false;
    }
    let crc = opengp150_core::crc16_modbus(&page_hdr[0..6])
        ^ opengp150_core::crc16_modbus(name)
        ^ opengp150_core::crc16_modbus(opnm_out);
    crc == expected
}

/// Erases persisted preset sector `1..=99` ONLY if its 4-byte header carries `SAVE_MAGIC_PRESET` (`OGP1`).
pub unsafe fn erase_preset_sector_if_present(bank_idx: usize) -> bool {
    if bank_idx < opengp150_core::PRESET_SLOT_MIN as usize
        || bank_idx > opengp150_core::PRESET_SLOT_MAX as usize
    {
        return false;
    }
    let sec_addr = FLASH_SAVE_BASE + ((bank_idx as u32 + 1) * FLASH_SECTOR_SIZE);
    let mut magic = [0u8; 4];
    if unsafe { ip_read(sec_addr, &mut magic) } && magic == SAVE_MAGIC_PRESET {
        unsafe { erase_sector_4k(sec_addr) }
    } else {
        true
    }
}

/// Erases persisted Cab IR bank slot `0..CAB_IR_BANK` ONLY if its header carries `SAVE_MAGIC_CAB`.
pub unsafe fn erase_cab_slot_if_present(bank_idx: usize) -> bool {
    let Some(sec_addr) = opengp150_core::cab_slot_flash_addr(bank_idx) else {
        return false;
    };
    let mut magic = [0u8; 4];
    if unsafe { ip_read(sec_addr, &mut magic) } && magic == SAVE_MAGIC_CAB {
        unsafe { erase_sector_4k(sec_addr) }
    } else {
        true
    }
}

/// Erases persisted NAM bank slot `0..NAM_BANK` across its 3 x 4 KB sectors ONLY if its header carries `SAVE_MAGIC_NAM`.
pub unsafe fn erase_nam_slot_if_present(bank_idx: usize) -> bool {
    let Some(base_addr) = opengp150_core::nam_slot_flash_addr(bank_idx) else {
        return false;
    };
    let mut magic = [0u8; 4];
    if unsafe { ip_read(base_addr, &mut magic) } && magic == SAVE_MAGIC_NAM {
        unsafe {
            erase_sector_4k(base_addr)
                && erase_sector_4k(base_addr + FLASH_SECTOR_SIZE)
                && erase_sector_4k(base_addr + 2 * FLASH_SECTOR_SIZE)
        }
    } else {
        true
    }
}

/// Erases persisted Setlist sector `0..SETLIST_COUNT` ONLY if it carries `OGS1` magic (safe inside save region).
pub unsafe fn erase_setlist_sector_if_present(idx: usize) -> bool {
    let Some(sec_addr) = opengp150_core::setlist_flash_addr(idx) else {
        return false;
    };
    let mut magic = [0u8; 4];
    if unsafe { ip_read(sec_addr, &mut magic) } && magic == *b"OGS1" {
        unsafe { erase_sector_4k(sec_addr) }
    } else {
        true
    }
}

/// Persists a single `Setlist` record (`OGS1` magic + CRC32) at `0x00FA_4000 + idx * 0x1000`.
pub unsafe fn save_setlist_to_flash(idx: usize, sl: &opengp150_core::Setlist) -> bool {
    let Some(sec_addr) = opengp150_core::setlist_flash_addr(idx) else {
        return false;
    };
    let mut rec = [0u8; opengp150_core::Setlist::FLASH_RECORD_LEN];
    sl.encode_flash_record(&mut rec);
    for _attempt in 0..2 {
        let ok = unsafe {
            erase_sector_4k(sec_addr)
                && program_span(sec_addr, &rec)
                && verify_span_ip(sec_addr, &rec)
        };
        if ok {
            return true;
        }
    }
    false
}

/// Loads a single `Setlist` record from `0x00FA_4000 + idx * 0x1000` (verifying `OGS1` magic + CRC32).
pub unsafe fn load_setlist_from_flash(idx: usize) -> Option<opengp150_core::Setlist> {
    let sec_addr = opengp150_core::setlist_flash_addr(idx)?;
    let mut rec = [0u8; opengp150_core::Setlist::FLASH_RECORD_LEN];
    if !unsafe { ip_read(sec_addr, &mut rec) } {
        return None;
    }
    opengp150_core::Setlist::decode_flash_record(&rec)
}

/// Persists one 4 KiB sector (`step` in `0..8`) of a `.ogfx` User FX plugin package
/// at `0x00FA_C000 + slot * 0x8000 + step * 0x1000` with readback verification.
pub unsafe fn save_user_fx_sector_step(slot: usize, step: usize, pkg: &[u8]) -> bool {
    let Some(base_addr) = opengp150_core::user_fx_slot_flash_addr(slot) else {
        return false;
    };
    if step >= 8 {
        return false;
    }
    let sec_addr = base_addr + (step as u32) * FLASH_SECTOR_SIZE;
    let start = step * (FLASH_SECTOR_SIZE as usize);
    if start >= pkg.len() {
        // Erase unused trailing sector only if non-empty.
        return unsafe { erase_sector_4k(sec_addr) };
    }
    let end = (start + FLASH_SECTOR_SIZE as usize).min(pkg.len());
    let chunk = &pkg[start..end];
    for _attempt in 0..2 {
        let ok = unsafe {
            erase_sector_4k(sec_addr)
                && program_span(sec_addr, chunk)
                && verify_span_ip(sec_addr, chunk)
        };
        if ok {
            return true;
        }
    }
    false
}

/// Updates only the first 4 KiB sector of a `.ogfx` slot (used for fast category re-classification).
pub unsafe fn save_user_fx_header_sector(slot: usize, pkg: &[u8]) -> bool {
    unsafe { save_user_fx_sector_step(slot, 0, pkg) }
}

/// Loads and CRC-verifies a `.ogfx` User FX plugin from NOR flash into `out_buf`.
pub unsafe fn load_user_fx_from_flash(
    slot: usize,
    out_buf: &mut [u8; opengp150_core::USER_FX_MAX_BYTES],
) -> Option<usize> {
    let base_addr = opengp150_core::user_fx_slot_flash_addr(slot)?;
    if !unsafe { ip_read(base_addr, &mut out_buf[..opengp150_core::USER_FX_HEADER_LEN]) } {
        return None;
    }
    let hdr = opengp150_core::UserFxHeader::decode(&out_buf[..opengp150_core::USER_FX_HEADER_LEN]).ok()?;
    let total = opengp150_core::USER_FX_HEADER_LEN + (hdr.code_len as usize);
    if total > opengp150_core::USER_FX_MAX_BYTES {
        return None;
    }
    if hdr.code_len > 0
        && !unsafe {
            ip_read(
                base_addr + opengp150_core::USER_FX_HEADER_LEN as u32,
                &mut out_buf[opengp150_core::USER_FX_HEADER_LEN..total],
            )
        }
    {
        return None;
    }
    if opengp150_core::UserFxHeader::validate_package(&out_buf[..total]).is_ok() {
        Some(total)
    } else {
        None
    }
}

/// Erases a User FX slot (8 x 4 KiB sectors) ONLY if its header carries `OGFX` magic.
pub unsafe fn erase_user_fx_slot_if_present(slot: usize) -> bool {
    let Some(base_addr) = opengp150_core::user_fx_slot_flash_addr(slot) else {
        return false;
    };
    let mut magic = [0u8; 4];
    if unsafe { ip_read(base_addr, &mut magic) } && magic == opengp150_core::OGFX_MAGIC {
        let mut ok = true;
        for step in 0..8u32 {
            if !unsafe { erase_sector_4k(base_addr + step * FLASH_SECTOR_SIZE) } {
                ok = false;
            }
        }
        ok
    } else {
        true
    }
}

/// Dedicated free 4 KiB SPI NOR sector for persistent crash dumps (above User FX `0x00FE_C000`,
/// inside `FLASH_SAVE_BASE..FLASH_TOTAL_SIZE_BYTES`, zero status-register writes).
pub const FLASH_CRASH_LOG_ADDR: u32 = 0x00FF_E000;

/// Persists a validated 64-byte `FaultDumpRecord` to `FLASH_CRASH_LOG_ADDR` (`0x00FF_E000`).
pub fn save_crash_dump(raw: &[u8; opengp150_core::FAULT_DUMP_WIRE_LEN]) -> bool {
    unsafe {
        erase_sector_4k(FLASH_CRASH_LOG_ADDR)
            && program_page(FLASH_CRASH_LOG_ADDR, raw)
            && verify_span_ip(FLASH_CRASH_LOG_ADDR, raw)
    }
}

/// Loads a persisted 64-byte `FaultDumpRecord` from `FLASH_CRASH_LOG_ADDR` if `OGCF` magic is present.
pub fn load_crash_dump(out: &mut [u8; opengp150_core::FAULT_DUMP_WIRE_LEN]) -> bool {
    unsafe { ip_read(FLASH_CRASH_LOG_ADDR, out) && out[0..4] == opengp150_core::FAULT_DUMP_MAGIC }
}

/// Erases the persistent crash-dump sector (`0x00FF_E000`).
pub fn clear_crash_dump() -> bool {
    unsafe { erase_sector_4k(FLASH_CRASH_LOG_ADDR) }
}
