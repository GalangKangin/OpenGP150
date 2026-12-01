// SPDX-License-Identifier: GPL-3.0-only
// OpenGP150-FW — Clean-room i.MX RT106x DMAMUX (0x400E_C000) & 32-channel eDMA (0x400E_8000) driver.

use crate::hal::{mmio_modify32, mmio_read32, mmio_write16, mmio_write32, mmio_write8, DMAMUX_BASE, EDMA_BASE};

const EDMA_CR: usize = EDMA_BASE + 0x00;
const EDMA_ERQ: usize = EDMA_BASE + 0x0C;
const EDMA_SERQ: usize = EDMA_BASE + 0x1B;
const EDMA_CERQ: usize = EDMA_BASE + 0x1A;
const EDMA_CDNE: usize = EDMA_BASE + 0x1C;
const EDMA_CINT: usize = EDMA_BASE + 0x1F;
const EDMA_INT: usize = EDMA_BASE + 0x24;
const EDMA_ERR: usize = EDMA_BASE + 0x2C;
const EDMA_TCD_BASE: usize = EDMA_BASE + 0x1000;

/// 32-byte hardware Transfer Control Descriptor (`TCD`) matching IMXRT1062 eDMA layout.
#[repr(C, align(32))]
#[derive(Clone, Copy, Default)]
pub struct Tcd {
    pub saddr: u32,
    pub soff: i16,
    pub attr: u16,
    pub nbytes_mloffno: u32,
    pub slast: i32,
    pub daddr: u32,
    pub doff: i16,
    pub citer_elinkno: u16,
    pub dlast_sga: i32,
    pub csr: u16,
    pub biter_elinkno: u16,
}

impl Tcd {
    /// Builds `TCD.ATTR` from source/destination transfer size exponents (`0=8b`, `1=16b`, `2=32b`).
    pub const fn attr_sizes(ssize_log2: u16, dsize_log2: u16) -> u16 {
        ((ssize_log2 & 0x7) << 8) | (dsize_log2 & 0x7)
    }

    pub const CSR_INTMAJOR: u16 = 1 << 1;
    pub const CSR_INTHALF: u16 = 1 << 2;
    pub const CSR_DREQ: u16 = 1 << 3;
    pub const CSR_DONE: u16 = 1 << 7;
}

/// Initializes eDMA controller (round-robin or fixed arbitration, minor loop mapping off).
pub unsafe fn init() {
    unsafe {
        mmio_write32(EDMA_ERQ, 0);
        mmio_write8(EDMA_CERQ, 0x40);
        // ERCA = 1 (round-robin), halt cleared, debug enabled.
        mmio_modify32(EDMA_CR, |cr| (cr & !0xFF) | (1 << 2) | (1 << 1));
        mmio_write32(EDMA_INT, 0xFFFF_FFFF);
        mmio_write32(EDMA_ERR, 0xFFFF_FFFF);
    }
}

/// Routes `channel` (`0..31`) in `DMAMUX` (`0x400E_C000`) to `source & 0x7F` (`FUN_0002213c` / `FUN_00004728`).
pub unsafe fn route_channel(channel: u8, dmamux_source: u32, periodic_trig: bool) {
    if channel >= 32 {
        return;
    }
    let reg = DMAMUX_BASE + (channel as usize) * 4;
    let src = dmamux_source & 0x7F;
    let mut val = src | (1 << 31); // ENBL = 1
    if periodic_trig {
        val |= 1 << 30;
    }
    unsafe {
        mmio_write32(reg, 0); // Disable before updating SOURCE per IMXRT106x RM
        mmio_write32(reg, val);
    }
}

/// Writes a 32-byte `Tcd` into hardware eDMA channel `channel` SRAM slot (`0x400E_9000 + ch * 32`).
pub unsafe fn write_tcd(channel: u8, tcd: &Tcd) {
    if channel >= 32 {
        return;
    }
    let dst = EDMA_TCD_BASE + (channel as usize) * 32;
    unsafe {
        mmio_write16(dst + 0x1C, 0); // clear DONE & flags before programming
        mmio_write32(dst + 0x00, tcd.saddr);
        mmio_write16(dst + 0x04, tcd.soff as u16);
        mmio_write16(dst + 0x06, tcd.attr);
        mmio_write32(dst + 0x08, tcd.nbytes_mloffno);
        mmio_write32(dst + 0x0C, tcd.slast as u32);
        mmio_write32(dst + 0x10, tcd.daddr);
        mmio_write16(dst + 0x14, tcd.doff as u16);
        mmio_write16(dst + 0x16, tcd.citer_elinkno);
        mmio_write32(dst + 0x18, tcd.dlast_sga as u32);
        mmio_write16(dst + 0x1E, tcd.biter_elinkno);
        mmio_write16(dst + 0x1C, tcd.csr);
    }
}

#[inline(always)]
pub unsafe fn enable_request(channel: u8) {
    if channel < 32 {
        unsafe { mmio_write8(EDMA_SERQ, channel) };
    }
}

#[inline(always)]
pub unsafe fn disable_request(channel: u8) {
    if channel < 32 {
        unsafe { mmio_write8(EDMA_CERQ, channel) };
    }
}

#[inline(always)]
pub unsafe fn clear_interrupt(channel: u8) {
    if channel < 32 {
        unsafe { mmio_write8(EDMA_CINT, channel) };
    }
}

#[inline(always)]
pub unsafe fn clear_done(channel: u8) {
    if channel < 32 {
        unsafe { mmio_write8(EDMA_CDNE, channel) };
    }
}

#[inline(always)]
pub unsafe fn channel_done(channel: u8) -> bool {
    if channel >= 32 {
        return false;
    }
    let tcd_csr = unsafe { mmio_read32(EDMA_TCD_BASE + (channel as usize) * 32 + 0x1C) };
    ((tcd_csr & 0xFFFF) & (Tcd::CSR_DONE as u32)) != 0
}

#[inline(always)]
pub unsafe fn channel_citer(channel: u8) -> u16 {
    if channel >= 32 {
        return 0;
    }
    let word = unsafe { mmio_read32(EDMA_TCD_BASE + (channel as usize) * 32 + 0x14) };
    (word >> 16) as u16
}

#[inline(always)]
pub unsafe fn clear_all_errors() {
    unsafe { mmio_write32(EDMA_ERR, 0xFFFF_FFFF) };
}

#[inline(always)]
pub unsafe fn erq_mask() -> u32 {
    unsafe { mmio_read32(EDMA_ERQ) }
}

#[inline(always)]
pub unsafe fn err_mask() -> u32 {
    unsafe { mmio_read32(EDMA_ERR) }
}
