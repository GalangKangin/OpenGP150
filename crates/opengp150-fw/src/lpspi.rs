// SPDX-License-Identifier: GPL-3.0-only
// OpenGP150-FW — Clean-room LPSPI1 (slave comms), LPSPI4 (ST7789V 320x240 display) & FlexPWM2 backlight driver.
// Extracted from GP-150 routines FUN_0002213c, FUN_000154c4, FUN_0002fa68, FUN_0002fbf0, FUN_0002fb88,
// FUN_0002ead0, FUN_00020f98, FUN_0001c750, FUN_0001c9f0 and ROM tables 0x00033cb4 / 0x000337b0.

use core::cell::UnsafeCell;
use core::sync::atomic::{AtomicU32, AtomicU8, Ordering};

use crate::edma::{self, Tcd};
use crate::hal::{
    dsb, mmio_modify16, mmio_modify32, mmio_read16, mmio_read32, mmio_write16, mmio_write32,
    nvic_enable_irq,
};
use crate::iomuxc::{gpio_enable_rising_irq, gpio_read_pin, gpio_write_pin, GPIO1_BASE, GPIO2_BASE};
use opengp150_core::bt_proto::{BtLinkState, LPSPI1_DMA_FRAME_LEN};

pub const LPSPI1_BASE: usize = 0x4039_4000;
pub const LPSPI4_BASE: usize = 0x403A_0000;
pub const FLEXPWM2_BASE: usize = 0x403E_0000;

const LPSPI_CLK_SRC_HZ: u32 = 132_000_000;
const LPSPI_PRESCALERS: [u32; 8] = [1, 2, 4, 8, 16, 32, 64, 128];

// LPSPI register offsets
const LPSPI_CR: usize = 0x10;
const LPSPI_SR: usize = 0x14;
const LPSPI_IER: usize = 0x18;
const LPSPI_DER: usize = 0x1C;
const LPSPI_CFGR1: usize = 0x24;
const LPSPI_CCR: usize = 0x40;
const LPSPI_FCR: usize = 0x58;
const LPSPI_TCR: usize = 0x60;
const LPSPI_TCR_RXMSK: u32 = 1 << 19; // bit 19 = RXMSK (bit 20 is CONTC, bit 21 is CONT, bit 18 is TXMSK)
const LPSPI_TDR: usize = 0x64;
const LPSPI_RSR: usize = 0x70;
const LPSPI_RDR: usize = 0x74;

// DMAMUX channels & sources observed in FUN_00005c04 (LPSPI1) & FUN_0002fa68 (LPSPI4)
pub const LPSPI1_RX_CH: u8 = 24;
pub const LPSPI1_TX_CH: u8 = 8;
const LPSPI1_DMAMUX_RX: u32 = 13; // 0x0D
const LPSPI1_DMAMUX_TX: u32 = 14; // 0x0E
const DMA8_DMA24_IRQ: u8 = 8;

const LPSPI4_RX_CH: u8 = 23;
const LPSPI4_TX_CH: u8 = 7;
const LPSPI4_DMAMUX_RX: u32 = 79; // 0x4F
const LPSPI4_DMAMUX_TX: u32 = 80; // 0x50

// ST7789V pins (`FUN_0002fa68` & `FUN_0002ead0`)
const LCD_DC_PIN: u8 = 1;    // GPIO2[1]
const LCD_RESET_PIN: u8 = 7; // GPIO2[7]
const LCD_TE_PIN: u8 = 9;    // GPIO1[9]
const GPIO1_COMBINED_0_15_IRQ: u8 = 80;

pub const LCD_WIDTH: u16 = 320;
pub const LCD_HEIGHT: u16 = 240;

/// Busy-wait in milliseconds scaled dynamically by `clocks::current_cpu_hz()`.
pub fn delay_ms(ms: u32) {
    let cpu_hz = crate::clocks::current_cpu_hz().max(24_000_000);
    let cyc_per_ms = cpu_hz / 1_000;
    let dwt_on = unsafe { (mmio_read32(0xE000_1000) & 1) != 0 };
    if dwt_on {
        let mut rem = ms;
        while rem > 0 {
            let chunk = rem.min(1000);
            let wait_cyc = chunk.saturating_mul(cyc_per_ms);
            let start = unsafe { crate::hal::dwt_cyccnt() };
            while unsafe { crate::hal::dwt_cyccnt() }.wrapping_sub(start) < wait_cyc {
                core::hint::spin_loop();
            }
            rem -= chunk;
        }
    } else {
        let iter_per_ms = (cpu_hz / 4_000).max(6_000);
        let total = ms.saturating_mul(iter_per_ms);
        for _ in 0..total {
            core::hint::spin_loop();
        }
    }
}

/// Initializes an LPSPI instance (`0x4039_4000` / `0x403A_0000`) in master or slave mode (`FUN_000154c4`).
pub unsafe fn lpspi_init(base: usize, master: bool, baud_hz: u32, frame_bits: u16, cpol: bool, cpha: bool) {
    let mut best_err = u32::MAX;
    let mut best_psc_idx = 0u32;
    let mut best_sckdiv = 0u32;

    if master && baud_hz > 0 {
        for (psc_idx, &psc) in LPSPI_PRESCALERS.iter().enumerate() {
            for sckdiv in 0..256u32 {
                let actual = LPSPI_CLK_SRC_HZ / (psc * (sckdiv + 2));
                if actual <= baud_hz {
                    let err = baud_hz - actual;
                    if err < best_err {
                        best_err = err;
                        best_psc_idx = psc_idx as u32;
                        best_sckdiv = sckdiv;
                        if err == 0 {
                            break;
                        }
                    }
                }
            }
            if best_err == 0 {
                break;
            }
        }
    }

    unsafe {
        // Software reset (`CR[RST] = 1`, `RTF | RRF`) and wait cleanly for the 132 MHz LPSPI clock domain.
        mmio_write32(base + LPSPI_CR, (1 << 1) | (1 << 8) | (1 << 9));
        dsb();
        for _ in 0..64 {
            core::hint::spin_loop();
        }
        mmio_write32(base + LPSPI_CR, 0);
        dsb();
        mmio_write32(base + LPSPI_DER, 0);
        mmio_write32(base + LPSPI_IER, 0);
        mmio_write32(base + LPSPI_SR, 0x3F00);

        let cfgr1 = if master { 1 } else { 0 };
        mmio_write32(base + LPSPI_CFGR1, cfgr1);
        if master {
            mmio_write32(base + LPSPI_CCR, best_sckdiv & 0xFF);
        }
        mmio_write32(base + LPSPI_FCR, 0);

        let framesz = frame_bits.saturating_sub(1) as u32 & 0xFFF;
        let tcr = ((best_psc_idx & 7) << 27)
            | (if cpha { 1 << 30 } else { 0 })
            | (if cpol { 1 << 31 } else { 0 })
            | framesz;
        mmio_write32(base + LPSPI_TCR, tcr);
        mmio_write32(base + LPSPI_CR, 1); // MEN
        mmio_write32(base + LPSPI_TCR, tcr);
    }
}

unsafe fn lpspi_wait_idle(base: usize) {
    for _ in 0..200_000 {
        if unsafe { (mmio_read32(base + LPSPI_SR) & (1 << 24)) == 0 } {
            break;
        }
        core::hint::spin_loop();
    }
}

unsafe fn lpspi_transfer_word(base: usize, word: u32) -> u32 {
    unsafe {
        for _ in 0..200_000 {
            if (mmio_read32(base + LPSPI_SR) & (1 << 0)) != 0 {
                break;
            }
            core::hint::spin_loop();
        }
        mmio_write32(base + LPSPI_TDR, word);
        for _ in 0..200_000 {
            if (mmio_read32(base + LPSPI_RSR) & (1 << 1)) == 0 {
                break;
            }
            core::hint::spin_loop();
        }
        mmio_read32(base + LPSPI_RDR)
    }
}

unsafe fn lpspi_set_frame_bits(base: usize, bits: u16) {
    unsafe {
        lpspi_wait_idle(base);
        mmio_modify32(base + LPSPI_TCR, |tcr| {
            (tcr & !(0xFFF | (0xF << 18))) | (bits.saturating_sub(1) as u32 & 0xFFF)
        });
    }
}

#[repr(C, align(32))]
struct AlignedSpiDmaBuf([u8; LPSPI1_DMA_FRAME_LEN]);

struct SpiSyncCell<T>(UnsafeCell<T>);
unsafe impl<T> Sync for SpiSyncCell<T> {}
impl<T> SpiSyncCell<T> {
    const fn new(val: T) -> Self {
        Self(UnsafeCell::new(val))
    }
    #[allow(clippy::mut_from_ref)]
    unsafe fn get_mut(&self) -> &mut T {
        unsafe { &mut *self.0.get() }
    }
}

#[unsafe(link_section = ".ocram_dma")]
static LPSPI1_TX_DMA_BUF: SpiSyncCell<AlignedSpiDmaBuf> =
    SpiSyncCell::new(AlignedSpiDmaBuf([0; LPSPI1_DMA_FRAME_LEN]));
#[unsafe(link_section = ".ocram_dma")]
static LPSPI1_RX_DMA_BUF: SpiSyncCell<AlignedSpiDmaBuf> =
    SpiSyncCell::new(AlignedSpiDmaBuf([0; LPSPI1_DMA_FRAME_LEN]));

// 0 = Idle, 1 = ArmedRx, 2 = ArmedTx, 3 = CompletedRx, 4 = CompletedTx
static LPSPI1_STATE: AtomicU8 = AtomicU8::new(0);
static LPSPI1_ARMED_MS: AtomicU32 = AtomicU32::new(0);
static LPSPI1_LAST_KICK_MS: AtomicU32 = AtomicU32::new(0);
static LPSPI1_RX_TIMEOUTS: AtomicU32 = AtomicU32::new(0);
static LPSPI1_TX_TIMEOUTS: AtomicU32 = AtomicU32::new(0);

/// Live GPIO1[10] level and LPSPI1 DMA timeout counters for host diagnostics.
pub fn lpspi1_diag_state() -> (bool, u16, u16) {
    let gpio1_10 = unsafe { gpio_read_pin(GPIO1_BASE, 10) };
    let rx_to = LPSPI1_RX_TIMEOUTS.load(Ordering::Relaxed).min(u16::MAX as u32) as u16;
    let tx_to = LPSPI1_TX_TIMEOUTS.load(Ordering::Relaxed).min(u16::MAX as u32) as u16;
    (gpio1_10, rx_to, tx_to)
}

/// Initializes LPSPI1 slave (`FUN_00005c04` / `FUN_000160cc`, SPI Mode 3 `CPOL=1, CPHA=1`, 8-bit) + DMAMUX routes & 3-pin handshake GPIOs.
pub unsafe fn init_lpspi1_slave() {
    unsafe {
        lpspi_init(LPSPI1_BASE, false, 0, 8, true, true);
        edma::route_channel(LPSPI1_RX_CH, LPSPI1_DMAMUX_RX, false);
        edma::route_channel(LPSPI1_TX_CH, LPSPI1_DMAMUX_TX, false);
        nvic_enable_irq(DMA8_DMA24_IRQ, 2, 2);
        LPSPI1_STATE.store(0, Ordering::Release);
        // Stock `0x5c6c..0x5c7c`: both GPIO2[8] and GPIO2[9] start LOW (`0`).
        gpio_write_pin(GPIO2_BASE, 8, false);
        gpio_write_pin(GPIO2_BASE, 9, false);
    }
}

unsafe fn arm_lpspi1_dma_transfer(state_code: u8, now_ms: u32) {
    let tx_ptr = unsafe { LPSPI1_TX_DMA_BUF.get_mut().0.as_ptr() as u32 };
    let rx_ptr = unsafe { LPSPI1_RX_DMA_BUF.get_mut().0.as_mut_ptr() as u32 };

    let tx_tcd = Tcd {
        saddr: tx_ptr,
        soff: 1,
        attr: Tcd::attr_sizes(0, 0),
        nbytes_mloffno: 1,
        slast: 0,
        daddr: (LPSPI1_BASE + LPSPI_TDR + 3) as u32,
        doff: 0,
        citer_elinkno: LPSPI1_DMA_FRAME_LEN as u16,
        dlast_sga: 0,
        csr: Tcd::CSR_DREQ,
        biter_elinkno: LPSPI1_DMA_FRAME_LEN as u16,
    };
    let rx_tcd = Tcd {
        saddr: (LPSPI1_BASE + LPSPI_RDR + 3) as u32,
        soff: 0,
        attr: Tcd::attr_sizes(0, 0),
        nbytes_mloffno: 1,
        slast: 0,
        daddr: rx_ptr,
        doff: 1,
        citer_elinkno: LPSPI1_DMA_FRAME_LEN as u16,
        dlast_sga: 0,
        csr: Tcd::CSR_DREQ | Tcd::CSR_INTMAJOR,
        biter_elinkno: LPSPI1_DMA_FRAME_LEN as u16,
    };

    unsafe {
        mmio_write32(LPSPI1_BASE + LPSPI_DER, 0);
        edma::disable_request(LPSPI1_TX_CH);
        edma::disable_request(LPSPI1_RX_CH);
        edma::clear_interrupt(LPSPI1_TX_CH);
        edma::clear_interrupt(LPSPI1_RX_CH);
        edma::clear_done(LPSPI1_TX_CH);
        edma::clear_done(LPSPI1_RX_CH);

        // Exact stock `LPSPI_SlaveTransferEDMA` (`0x162fc..0x1638c`) sequence:
        // 1) FCR = 4 (TXWATER = 4 so TDF stays asserted after pushing TCR into TX FIFO!), disable MEN while updating CFGR1
        mmio_write32(LPSPI1_BASE + LPSPI_FCR, 4);
        mmio_modify32(LPSPI1_BASE + LPSPI_CR, |cr| cr & !1);
        mmio_modify32(LPSPI1_BASE + LPSPI_CFGR1, |cfg| {
            let base_cfg = cfg & !((1 << 3) | (1 << 26)); // NOSTALL = 0
            if state_code == 1 {
                base_cfg | (1 << 26) // OUTCFG = 1 when RX-only (`0x16334`)
            } else {
                base_cfg
            }
        });
        // 2) Enable MEN = 1, then reset TX/RX FIFOs (`RTF | RRF = 0x300`), clear SR, and push TCR (`0xC040_0007`)
        //    AFTER `RTF | RRF` so the 8-bit Mode 3 command word is not flushed from the TX FIFO!
        mmio_modify32(LPSPI1_BASE + LPSPI_CR, |cr| cr | 1);
        mmio_modify32(LPSPI1_BASE + LPSPI_CR, |cr| cr | (1 << 8) | (1 << 9));
        mmio_write32(LPSPI1_BASE + LPSPI_SR, 0x0100_3F03);
        mmio_modify32(LPSPI1_BASE + LPSPI_IER, |ier| ier & !0x3F03);
        mmio_write32(LPSPI1_BASE + LPSPI_TCR, 0xC040_0007);

        edma::write_tcd(LPSPI1_RX_CH, &rx_tcd);
        edma::write_tcd(LPSPI1_TX_CH, &tx_tcd);
        LPSPI1_ARMED_MS.store(now_ms, Ordering::Relaxed);
        LPSPI1_STATE.store(state_code, Ordering::Release);
        dsb();
        edma::enable_request(LPSPI1_RX_CH);
        edma::enable_request(LPSPI1_TX_CH);
        mmio_write32(LPSPI1_BASE + LPSPI_DER, 0x03); // TDDE | RDDE
        dsb();
        // Assert GPIO2[9] HIGH (`0x5d70` / `0x5dac`) to trigger JieLi U12 SPI Master to clock 172 bytes.
        gpio_write_pin(GPIO2_BASE, 9, true);

        // Wait up to ~600 us (`0x5d80` / `0x5dbc`) for the 172-byte SPI burst to complete.
        for _ in 0..80_000u32 {
            let cur = LPSPI1_STATE.load(Ordering::Acquire);
            if cur == 3 || cur == 4 || cur == 0 {
                break;
            }
            if edma::channel_done(LPSPI1_RX_CH) {
                handle_lpspi1_dma_irq();
                break;
            }
            core::hint::spin_loop();
        }
    }
}

/// ISR for `DMA8_DMA24_IRQHandler` (Vector 24 / NVIC IRQ 8): completes a 172-byte LPSPI1 Slave DMA transaction (`0x5de0`).
pub unsafe fn handle_lpspi1_dma_irq() {
    unsafe {
        mmio_write32(LPSPI1_BASE + LPSPI_DER, 0);
        edma::disable_request(LPSPI1_TX_CH);
        edma::disable_request(LPSPI1_RX_CH);
        edma::clear_interrupt(LPSPI1_TX_CH);
        edma::clear_interrupt(LPSPI1_RX_CH);
        edma::clear_done(LPSPI1_TX_CH);
        edma::clear_done(LPSPI1_RX_CH);
        gpio_write_pin(GPIO2_BASE, 9, false);
        if LPSPI1_STATE
            .compare_exchange(1, 3, Ordering::AcqRel, Ordering::Acquire)
            .is_ok()
        {
            // Stock `0x5e1c..0x5e34`: on RX completion, clear GPIO2[9]=0 and GPIO2[8]=0.
            gpio_write_pin(GPIO2_BASE, 8, false);
        } else {
            // Stock `0x5dfa..0x5e18`: on TX completion, clear GPIO2[9]=0.
            let _ = LPSPI1_STATE.compare_exchange(2, 4, Ordering::AcqRel, Ordering::Acquire);
        }
    }
}

/// Non-blocking main-loop service for JieLi (`U12`) Bluetooth Audio + BLE MIDI over `LPSPI1` Slave DMA.
/// If a 172-byte RX DMA frame completed, copies it into `out_rx_dma` and returns `true`.
pub unsafe fn lpspi1_service(
    now_ms: u32,
    bt: &mut BtLinkState,
    out_rx_dma: &mut [u8; LPSPI1_DMA_FRAME_LEN],
) -> bool {
    let mut st = LPSPI1_STATE.load(Ordering::Acquire);
    let mut got_rx = false;

    if (st == 1 || st == 2) && unsafe { edma::channel_done(LPSPI1_RX_CH) } {
        unsafe { handle_lpspi1_dma_irq() };
        st = LPSPI1_STATE.load(Ordering::Acquire);
    }

    if st == 3 {
        let rx_buf = unsafe { &mut LPSPI1_RX_DMA_BUF.get_mut().0 };
        out_rx_dma.copy_from_slice(rx_buf);
        rx_buf.fill(0);
        LPSPI1_STATE.store(0, Ordering::Release);
        return true;
    } else if st == 4 {
        let tx_buf = unsafe { &mut LPSPI1_TX_DMA_BUF.get_mut().0 };
        tx_buf.fill(0);
        LPSPI1_STATE.store(0, Ordering::Release);
        st = 0;
    }

    if st == 1 || st == 2 {
        let armed_ms = LPSPI1_ARMED_MS.load(Ordering::Relaxed);
        let elapsed = now_ms.wrapping_sub(armed_ms);
        let citer = unsafe { edma::channel_citer(LPSPI1_RX_CH) };
        let untouched = citer == LPSPI1_DMA_FRAME_LEN as u16;
        if (untouched && elapsed >= 20) || elapsed >= 50 {
            if st == 1 {
                let prev = LPSPI1_RX_TIMEOUTS.load(Ordering::Relaxed);
                LPSPI1_RX_TIMEOUTS.store(prev.wrapping_add(1), Ordering::Relaxed);
            } else {
                let prev = LPSPI1_TX_TIMEOUTS.load(Ordering::Relaxed);
                LPSPI1_TX_TIMEOUTS.store(prev.wrapping_add(1), Ordering::Relaxed);
            }
            unsafe {
                mmio_write32(LPSPI1_BASE + LPSPI_DER, 0);
                edma::disable_request(LPSPI1_TX_CH);
                edma::disable_request(LPSPI1_RX_CH);
                edma::clear_interrupt(LPSPI1_TX_CH);
                edma::clear_interrupt(LPSPI1_RX_CH);
                edma::clear_done(LPSPI1_TX_CH);
                edma::clear_done(LPSPI1_RX_CH);
                gpio_write_pin(GPIO2_BASE, 9, false);
                gpio_write_pin(GPIO2_BASE, 8, false);
            }
            LPSPI1_STATE.store(0, Ordering::Release);
            return false;
        }
    }

    if st == 0 {
        let last_kick = LPSPI1_LAST_KICK_MS.load(Ordering::Relaxed);
        let idle_high = unsafe { gpio_read_pin(GPIO1_BASE, 10) };
        if bt.is_idle_off() && idle_high && now_ms.wrapping_sub(last_kick) < 20 {
            return got_rx;
        }
        let idle_poll_ms = if bt.ble_connected { 5 } else { 10 };
        if !bt.has_pending_tx() && idle_high && now_ms.wrapping_sub(last_kick) < idle_poll_ms {
            return got_rx;
        }

        unsafe {
            // Stock `0x5d36..0x5d4c`: assert GPIO2[8] HIGH, brief settle, then sample GPIO1[10].
            gpio_write_pin(GPIO2_BASE, 8, true);
            for _ in 0..200u32 {
                core::hint::spin_loop();
            }
            let req_high = gpio_read_pin(GPIO1_BASE, 10);
            LPSPI1_LAST_KICK_MS.store(now_ms, Ordering::Relaxed);
            if !req_high {
                // JieLi pulled GPIO1[10] LOW requesting to transmit a 172-byte packet to RT1062 (`0x5d8c`).
                let tx_buf = &mut LPSPI1_TX_DMA_BUF.get_mut().0;
                tx_buf.fill(0);
                let rx_buf = &mut LPSPI1_RX_DMA_BUF.get_mut().0;
                rx_buf.fill(0);
                arm_lpspi1_dma_transfer(1, now_ms);
            } else if bt.has_pending_tx() {
                // GPIO1[10] is HIGH (JieLi idle) and RT1062 has a TX frame queued (`0x5d4e`).
                let tx_buf = &mut LPSPI1_TX_DMA_BUF.get_mut().0;
                if bt.poll_next_tx_frame(now_ms, tx_buf) {
                    let rx_buf = &mut LPSPI1_RX_DMA_BUF.get_mut().0;
                    rx_buf.fill(0);
                    arm_lpspi1_dma_transfer(2, now_ms);
                }
            }
        }

        // If the synchronous wait inside `arm_lpspi1_dma_transfer` already completed RX (`st == 3`) or TX (`st == 4`),
        // harvest it immediately on this tick just like stock `0x17e68 -> 0x17e6c`!
        let post_st = LPSPI1_STATE.load(Ordering::Acquire);
        if post_st == 3 {
            let rx_buf = unsafe { &mut LPSPI1_RX_DMA_BUF.get_mut().0 };
            out_rx_dma.copy_from_slice(rx_buf);
            got_rx = true;
            rx_buf.fill(0);
            LPSPI1_STATE.store(0, Ordering::Release);
        } else if post_st == 4 {
            let tx_buf = unsafe { &mut LPSPI1_TX_DMA_BUF.get_mut().0 };
            tx_buf.fill(0);
            LPSPI1_STATE.store(0, Ordering::Release);
        }
    }
    got_rx
}

unsafe fn lcd_send(data: &[u8], is_data: bool) {
    unsafe {
        gpio_write_pin(GPIO2_BASE, LCD_DC_PIN, is_data);
        if is_data && data.len() >= 16 {
            lpspi_set_frame_bits(LPSPI4_BASE, 16);
            for pair in data.chunks_exact(2) {
                let w = u16::from_le_bytes([pair[0], pair[1]]) as u32;
                let _ = lpspi_transfer_word(LPSPI4_BASE, w);
            }
            if data.len() % 2 != 0 {
                lpspi_set_frame_bits(LPSPI4_BASE, 8);
                let _ = lpspi_transfer_word(LPSPI4_BASE, data[data.len() - 1] as u32);
            } else {
                lpspi_set_frame_bits(LPSPI4_BASE, 8);
            }
        } else {
            lpspi_set_frame_bits(LPSPI4_BASE, 8);
            for &b in data {
                let _ = lpspi_transfer_word(LPSPI4_BASE, b as u32);
            }
        }
        lpspi_wait_idle(LPSPI4_BASE);
    }
}

#[inline]
unsafe fn lcd_cmd(cmd: u8) {
    unsafe { lcd_send(&[cmd], false) };
}

#[inline]
unsafe fn lcd_cmd_data(cmd: u8, payload: &[u8]) {
    unsafe {
        lcd_send(&[cmd], false);
        if !payload.is_empty() {
            lcd_send(payload, true);
        }
    }
}

/// Initializes ST7789V 320x240 display over `LPSPI4` (datasheet-compliant `12 MHz` init,
/// then `33 MHz` runtime pixel bursts), `GPIO2[7]` reset, `GPIO2[1]` DC & `GPIO1[9]` TE.
pub unsafe fn init_st7789v_display() {
    // ROM gamma & porch tables from `0x0003_37B0`
    const PORCH_B2: [u8; 5] = [0x0C, 0x0C, 0x00, 0x33, 0x33];
    const GAMMA_E0: [u8; 14] = [
        0xD0, 0x0C, 0x12, 0x0E, 0x0D, 0x08, 0x36, 0x44, 0x4B, 0x39, 0x15, 0x15, 0x2C, 0x2F,
    ];
    const GAMMA_E1: [u8; 14] = [
        0xD0, 0x09, 0x0E, 0x08, 0x07, 0x14, 0x35, 0x43, 0x4B, 0x36, 0x12, 0x13, 0x29, 0x2D,
    ];

    unsafe {
        // Use 12 MHz during command/register initialization (within ST7789V 15.15 MHz spec).
        lpspi_init(LPSPI4_BASE, true, 12_000_000, 8, false, false);
        edma::route_channel(LPSPI4_RX_CH, LPSPI4_DMAMUX_RX, false);
        edma::route_channel(LPSPI4_TX_CH, LPSPI4_DMAMUX_TX, false);

        // TE IRQ on `GPIO1[9]` rising edge (`NVIC IRQ 80`)
        gpio_enable_rising_irq(GPIO1_BASE, LCD_TE_PIN);
        nvic_enable_irq(GPIO1_COMBINED_0_15_IRQ, 2, 0);

        // Generous hardware reset + ST7789V >=120 ms warm-reset recovery from Sleep Out.
        gpio_write_pin(GPIO2_BASE, LCD_RESET_PIN, true);
        delay_ms(2);
        gpio_write_pin(GPIO2_BASE, LCD_RESET_PIN, false);
        delay_ms(20);
        gpio_write_pin(GPIO2_BASE, LCD_RESET_PIN, true);
        delay_ms(130);

        lcd_cmd(0x01); // SWRESET (clears warm-boot residual panel state)
        delay_ms(130);
        lcd_cmd(0x11); // SLPOUT
        delay_ms(130); // ST7789V datasheet >= 120 ms Sleep-Out recovery
        lcd_cmd(0x38); // IDMOFF
        lcd_cmd(0x13); // NORON
        lcd_cmd(0x21); // INVON
        lcd_cmd_data(0x36, &[0x60]);
        lcd_cmd_data(0x3A, &[0x55]);
        lcd_cmd_data(0x51, &[0xFF]);
        lcd_cmd_data(0xB0, &[0x00, 0xF8]);
        lcd_cmd_data(0xB2, &PORCH_B2);
        lcd_cmd_data(0xB7, &[0x75]);
        lcd_cmd_data(0xBB, &[0x1C]);
        lcd_cmd_data(0xC0, &[0x2C]);
        lcd_cmd_data(0xC2, &[0x01]);
        lcd_cmd_data(0xC3, &[0x13]);
        lcd_cmd_data(0xC4, &[0x20]);
        lcd_cmd_data(0xC6, &[0x1F]);
        lcd_cmd_data(0xD0, &[0xA4, 0xA1]);
        lcd_cmd_data(0xD6, &[0xA1]);
        lcd_cmd_data(0xE0, &GAMMA_E0);
        lcd_cmd_data(0xE1, &GAMMA_E1);
        lcd_cmd_data(0xC6, &[0x1F]);
        lcd_cmd_data(0x35, &[0x00]); // TEON
        lcd_cmd_data(0x44, &[0x00, 0x00]); // TESCAN

        lcd_fill_solid(0, 0, LCD_WIDTH - 1, LCD_HEIGHT - 1, rgb565(11, 13, 16));
        LCD_FB.get_mut().fill(rgb565(11, 13, 16).swap_bytes());
        delay_ms(20);
        lcd_cmd(0x29); // DISPON
        // Raise LPSPI4 to reliable 33 MHz for fast runtime dirty-rect bursts after panel init settles.
        lpspi_wait_idle(LPSPI4_BASE);
        lpspi_init(LPSPI4_BASE, true, 33_000_000, 8, false, false);
    }
}

/// Sets ST7789V active pixel window (`0x2A` CASET, `0x2B` RASET) (`FUN_0002f928`).
pub unsafe fn lcd_set_window(x0: u16, y0: u16, x1: u16, y1: u16) {
    let caset = [(x0 >> 8) as u8, x0 as u8, (x1 >> 8) as u8, x1 as u8];
    let raset = [(y0 >> 8) as u8, y0 as u8, (y1 >> 8) as u8, y1 as u8];
    unsafe {
        lcd_cmd_data(0x2A, &caset);
        lcd_cmd_data(0x2B, &raset);
    }
}

/// Fills rectangle `[x0..=x1, y0..=y1]` with solid RGB565 pixel `color` using fast
/// 16-bit TX-only FIFO bursting (`RXMSK=1`, `TXWATER=8`).
pub unsafe fn lcd_fill_solid(x0: u16, y0: u16, x1: u16, y1: u16, color: u16) {
    let w = (x1.saturating_sub(x0) as u32) + 1;
    let h = (y1.saturating_sub(y0) as u32) + 1;
    let count = w * h;
    unsafe {
        lcd_set_window(x0, y0, x1, y1);
        lcd_cmd(0x2C);
        gpio_write_pin(GPIO2_BASE, LCD_DC_PIN, true);
        lpspi_wait_idle(LPSPI4_BASE);
        let old_tcr = mmio_read32(LPSPI4_BASE + LPSPI_TCR);
        mmio_write32(LPSPI4_BASE + LPSPI_FCR, 8);
        mmio_write32(
            LPSPI4_BASE + LPSPI_TCR,
            (old_tcr & !(0xFFF | (7 << 18) | (1 << 21))) | 15 | LPSPI_TCR_RXMSK,
        );
        let wire_color = color.swap_bytes() as u32;
        for _ in 0..count {
            let mut ok = false;
            for _ in 0..200_000u32 {
                if (mmio_read32(LPSPI4_BASE + LPSPI_SR) & 1) != 0 {
                    ok = true;
                    break;
                }
                core::hint::spin_loop();
            }
            if !ok {
                break;
            }
            mmio_write32(LPSPI4_BASE + LPSPI_TDR, wire_color);
        }
        lpspi_wait_idle(LPSPI4_BASE);
        mmio_write32(LPSPI4_BASE + LPSPI_FCR, 0);
        mmio_modify32(LPSPI4_BASE + LPSPI_CR, |cr| cr | (1 << 8) | (1 << 9)); // RTF | RRF
        dsb();
        mmio_write32(LPSPI4_BASE + LPSPI_TCR, old_tcr & !(0xF << 18));
        mmio_write32(LPSPI4_BASE + LPSPI_SR, 0x3F00);
        lpspi_wait_idle(LPSPI4_BASE);
    }
}

static BACKLIGHT_READY: core::sync::atomic::AtomicBool = core::sync::atomic::AtomicBool::new(false);
const BACKLIGHT_PWM_PERIOD: u16 = 18_750; // 150 MHz / 4 / 2000 Hz = 18_750 (<= i16::MAX)

/// Initializes FlexPWM2 (`0x403E_0000`) SM0 ChA at 2 kHz (`150 MHz` IPG clock / 4) and sets `duty_percent` (`10..=100`).
pub unsafe fn init_backlight_pwm(duty_percent: u8) {
    // Submodule 0 register offsets relative to FLEXPWM2_BASE
    const SM0_INIT: usize = FLEXPWM2_BASE + 0x02;
    const SM0_CTRL2: usize = FLEXPWM2_BASE + 0x04;
    const SM0_CTRL: usize = FLEXPWM2_BASE + 0x06;
    const SM0_VAL0: usize = FLEXPWM2_BASE + 0x0A;
    const SM0_VAL1: usize = FLEXPWM2_BASE + 0x0E;
    const SM0_VAL2: usize = FLEXPWM2_BASE + 0x12;
    const SM0_VAL3: usize = FLEXPWM2_BASE + 0x16;
    const SM0_OCTRL: usize = FLEXPWM2_BASE + 0x22;
    const SM0_STS: usize = FLEXPWM2_BASE + 0x24;
    const SM0_DISMAP0: usize = FLEXPWM2_BASE + 0x2C;
    const SM0_DISMAP1: usize = FLEXPWM2_BASE + 0x2E;
    const OUTEN: usize = FLEXPWM2_BASE + 0x180;
    const MASK: usize = FLEXPWM2_BASE + 0x182;
    const SWCOUT: usize = FLEXPWM2_BASE + 0x184;
    const DTSRCSEL: usize = FLEXPWM2_BASE + 0x186;
    const MCTRL: usize = FLEXPWM2_BASE + 0x188;
    const FSTS: usize = FLEXPWM2_BASE + 0x18E;

    let period: u16 = BACKLIGHT_PWM_PERIOD;
    let half = period / 2;
    let pct = duty_percent.clamp(10, 100) as u32;

    unsafe {
        // Explicitly ensure FlexPWM2 clock gate (CCM_CCGR4[CG9], bits 19:18) is enabled.
        crate::hal::mmio_modify32(0x400F_C078, |v| v | (3 << 18));
        mmio_modify16(MCTRL, |m| (m & !0x0100) | (1 << 4)); // Stop RUN(0), set CLDOK(0)
        // Clear warm-boot residual software output-force / dead-time source / fault-disable state.
        mmio_write16(SWCOUT, 0);
        mmio_write16(DTSRCSEL, 0);
        mmio_write16(SM0_DISMAP0, 0);
        mmio_write16(SM0_DISMAP1, 0);
        mmio_write16(SM0_OCTRL, 0);
        mmio_write16(FSTS, 0x000F); // clear any warm-boot latched PWM fault flags (W1C)
        mmio_write16(SM0_STS, 0x3FFF);
        mmio_write16(MASK, (mmio_read16(MASK) & !(1 << 8)) | (1 << 12)); // unmask PWMA(0), UPDATE_MASK(0)
        mmio_write16(SM0_CTRL2, (1 << 15) | (1 << 14) | (1 << 13)); // DBGEN | WAITEN | INDEP, CLK_SEL=IPBus, INIT_SEL=local
        mmio_write16(SM0_CTRL, (2 << 4) | (1 << 10)); // PRSC = /4, LDFQ = 0, FULL = 1
        mmio_write16(SM0_DISMAP0, mmio_read16(SM0_DISMAP0) & 0xFFF0);
        mmio_write16(SM0_DISMAP1, mmio_read16(SM0_DISMAP1) & 0xFFF0);
        mmio_write16(SM0_INIT, 0);
        mmio_write16(SM0_VAL0, half);
        mmio_write16(SM0_VAL1, period - 1);
        mmio_write16(SM0_OCTRL, 0);
        mmio_modify16(OUTEN, |v| v | (1 << 8)); // PWMA_EN(0)
        mmio_write16(SM0_VAL2, 0);
        mmio_write16(SM0_VAL3, ((period as u32 * pct) / 100) as u16);
        mmio_modify16(MCTRL, |m| m | 0x0101); // RUN(0) | LDOK(0)
    }
    BACKLIGHT_READY.store(true, Ordering::Release);
}

/// Updates FlexPWM2 SM0 ChA LCD backlight duty cycle (`10..=100%`) safely after PWM init.
pub unsafe fn set_backlight_brightness(duty_percent: u8) {
    if !BACKLIGHT_READY.load(Ordering::Acquire) {
        return;
    }
    const SM0_VAL3: usize = FLEXPWM2_BASE + 0x16;
    const MCTRL: usize = FLEXPWM2_BASE + 0x188;
    let pct = duty_percent.clamp(10, 100) as u32;
    let val3 = ((BACKLIGHT_PWM_PERIOD as u32 * pct) / 100) as u16;
    unsafe {
        mmio_modify16(MCTRL, |m| m | (1 << 4)); // CLDOK(0)
        mmio_write16(SM0_VAL3, val3);
        mmio_modify16(MCTRL, |m| m | 0x0101); // RUN(0) | LDOK(0)
    }
}

/// Converts 8-bit R, G, B channels into RGB565.
pub const fn rgb565(r: u8, g: u8, b: u8) -> u16 {
    (((r as u16) & 0xF8) << 8) | (((g as u16) & 0xFC) << 3) | ((b as u16) >> 3)
}

/// Bounds-checked rectangle fill (`w`x`h` pixels at `(x, y)`).
pub unsafe fn lcd_draw_rect(x: u16, y: u16, w: u16, h: u16, color: u16) {
    if w == 0 || h == 0 || x >= LCD_WIDTH || y >= LCD_HEIGHT {
        return;
    }
    let x1 = x.saturating_add(w - 1).min(LCD_WIDTH - 1);
    let y1 = y.saturating_add(h - 1).min(LCD_HEIGHT - 1);
    unsafe { lcd_fill_solid(x, y, x1, y1, color) };
}

/// 5x7 column-major bitmap font for printable ASCII `0x20..=0x7E` (LSB = top row).
#[rustfmt::skip]
static FONT_5X7: [[u8; 5]; 95] = [
    [0x00, 0x00, 0x00, 0x00, 0x00], // ' '
    [0x00, 0x00, 0x5F, 0x00, 0x00], // '!'
    [0x00, 0x07, 0x00, 0x07, 0x00], // '"'
    [0x14, 0x7F, 0x14, 0x7F, 0x14], // '#'
    [0x24, 0x2A, 0x7F, 0x2A, 0x12], // '$'
    [0x23, 0x13, 0x08, 0x64, 0x62], // '%'
    [0x36, 0x49, 0x55, 0x22, 0x50], // '&'
    [0x00, 0x05, 0x03, 0x00, 0x00], // '\''
    [0x00, 0x1C, 0x22, 0x41, 0x00], // '('
    [0x00, 0x41, 0x22, 0x1C, 0x00], // ')'
    [0x14, 0x08, 0x3E, 0x08, 0x14], // '*'
    [0x08, 0x08, 0x3E, 0x08, 0x08], // '+'
    [0x00, 0x50, 0x30, 0x00, 0x00], // ','
    [0x08, 0x08, 0x08, 0x08, 0x08], // '-'
    [0x00, 0x60, 0x60, 0x00, 0x00], // '.'
    [0x20, 0x10, 0x08, 0x04, 0x02], // '/'
    [0x3E, 0x51, 0x49, 0x45, 0x3E], // '0'
    [0x00, 0x42, 0x7F, 0x40, 0x00], // '1'
    [0x42, 0x61, 0x51, 0x49, 0x46], // '2'
    [0x21, 0x41, 0x45, 0x4B, 0x31], // '3'
    [0x18, 0x14, 0x12, 0x7F, 0x10], // '4'
    [0x27, 0x45, 0x45, 0x45, 0x39], // '5'
    [0x3C, 0x4A, 0x49, 0x49, 0x30], // '6'
    [0x01, 0x71, 0x09, 0x05, 0x03], // '7'
    [0x36, 0x49, 0x49, 0x49, 0x36], // '8'
    [0x06, 0x49, 0x49, 0x29, 0x1E], // '9'
    [0x00, 0x36, 0x36, 0x00, 0x00], // ':'
    [0x00, 0x56, 0x36, 0x00, 0x00], // ';'
    [0x08, 0x14, 0x22, 0x41, 0x00], // '<'
    [0x14, 0x14, 0x14, 0x14, 0x14], // '='
    [0x00, 0x41, 0x22, 0x14, 0x08], // '>'
    [0x02, 0x01, 0x51, 0x09, 0x06], // '?'
    [0x32, 0x49, 0x79, 0x41, 0x3E], // '@'
    [0x7E, 0x11, 0x11, 0x11, 0x7E], // 'A'
    [0x7F, 0x49, 0x49, 0x49, 0x36], // 'B'
    [0x3E, 0x41, 0x41, 0x41, 0x22], // 'C'
    [0x7F, 0x41, 0x41, 0x22, 0x1C], // 'D'
    [0x7F, 0x49, 0x49, 0x49, 0x41], // 'E'
    [0x7F, 0x09, 0x09, 0x09, 0x01], // 'F'
    [0x3E, 0x41, 0x49, 0x49, 0x7A], // 'G'
    [0x7F, 0x08, 0x08, 0x08, 0x7F], // 'H'
    [0x00, 0x41, 0x7F, 0x41, 0x00], // 'I'
    [0x20, 0x40, 0x41, 0x3F, 0x01], // 'J'
    [0x7F, 0x08, 0x14, 0x22, 0x41], // 'K'
    [0x7F, 0x40, 0x40, 0x40, 0x40], // 'L'
    [0x7F, 0x02, 0x0C, 0x02, 0x7F], // 'M'
    [0x7F, 0x04, 0x08, 0x10, 0x7F], // 'N'
    [0x3E, 0x41, 0x41, 0x41, 0x3E], // 'O'
    [0x7F, 0x09, 0x09, 0x09, 0x06], // 'P'
    [0x3E, 0x41, 0x51, 0x21, 0x5E], // 'Q'
    [0x7F, 0x09, 0x19, 0x29, 0x46], // 'R'
    [0x46, 0x49, 0x49, 0x49, 0x31], // 'S'
    [0x01, 0x01, 0x7F, 0x01, 0x01], // 'T'
    [0x3F, 0x40, 0x40, 0x40, 0x3F], // 'U'
    [0x1F, 0x20, 0x40, 0x20, 0x1F], // 'V'
    [0x3F, 0x40, 0x38, 0x40, 0x3F], // 'W'
    [0x63, 0x14, 0x08, 0x14, 0x63], // 'X'
    [0x07, 0x08, 0x70, 0x08, 0x07], // 'Y'
    [0x61, 0x51, 0x49, 0x45, 0x43], // 'Z'
    [0x00, 0x7F, 0x41, 0x41, 0x00], // '['
    [0x02, 0x04, 0x08, 0x10, 0x20], // '\\'
    [0x00, 0x41, 0x41, 0x7F, 0x00], // ']'
    [0x04, 0x02, 0x01, 0x02, 0x04], // '^'
    [0x40, 0x40, 0x40, 0x40, 0x40], // '_'
    [0x00, 0x01, 0x02, 0x04, 0x00], // '`'
    [0x20, 0x54, 0x54, 0x54, 0x78], // 'a'
    [0x7F, 0x48, 0x44, 0x44, 0x38], // 'b'
    [0x38, 0x44, 0x44, 0x44, 0x20], // 'c'
    [0x38, 0x44, 0x44, 0x48, 0x7F], // 'd'
    [0x38, 0x54, 0x54, 0x54, 0x18], // 'e'
    [0x08, 0x7E, 0x09, 0x01, 0x02], // 'f'
    [0x0C, 0x52, 0x52, 0x52, 0x3E], // 'g'
    [0x7F, 0x08, 0x04, 0x04, 0x78], // 'h'
    [0x00, 0x44, 0x7D, 0x40, 0x00], // 'i'
    [0x20, 0x40, 0x44, 0x3D, 0x00], // 'j'
    [0x7F, 0x10, 0x28, 0x44, 0x00], // 'k'
    [0x00, 0x41, 0x7F, 0x40, 0x00], // 'l'
    [0x7C, 0x04, 0x18, 0x04, 0x78], // 'm'
    [0x7C, 0x08, 0x04, 0x04, 0x78], // 'n'
    [0x38, 0x44, 0x44, 0x44, 0x38], // 'o'
    [0x7C, 0x14, 0x14, 0x14, 0x08], // 'p'
    [0x08, 0x14, 0x14, 0x18, 0x7C], // 'q'
    [0x7C, 0x08, 0x04, 0x04, 0x08], // 'r'
    [0x48, 0x54, 0x54, 0x54, 0x20], // 's'
    [0x04, 0x3F, 0x44, 0x40, 0x20], // 't'
    [0x3C, 0x40, 0x40, 0x20, 0x7C], // 'u'
    [0x1C, 0x20, 0x40, 0x20, 0x1C], // 'v'
    [0x3C, 0x40, 0x30, 0x40, 0x3C], // 'w'
    [0x44, 0x28, 0x10, 0x28, 0x44], // 'x'
    [0x0C, 0x50, 0x50, 0x50, 0x3C], // 'y'
    [0x44, 0x64, 0x54, 0x4C, 0x44], // 'z'
    [0x00, 0x08, 0x36, 0x41, 0x00], // '{'
    [0x00, 0x00, 0x7F, 0x00, 0x00], // '|'
    [0x00, 0x41, 0x36, 0x08, 0x00], // '}'
    [0x08, 0x04, 0x08, 0x10, 0x08], // '~'
];

/// Renders a single ASCII glyph at `(x, y)` in a `(6*scale) x (7*scale)` cell.
pub unsafe fn lcd_draw_char(x: u16, y: u16, ch: u8, fg: u16, bg: u16, scale: u8) {
    let s = scale.max(1) as u16;
    let cell_w = 6 * s;
    let cell_h = 7 * s;
    if x + cell_w > LCD_WIDTH || y + cell_h > LCD_HEIGHT {
        return;
    }
    let idx = if (0x20..=0x7E).contains(&ch) {
        (ch - 0x20) as usize
    } else {
        0
    };
    let glyph = &FONT_5X7[idx];

    unsafe {
        lcd_set_window(x, y, x + cell_w - 1, y + cell_h - 1);
        lcd_cmd(0x2C);
        gpio_write_pin(GPIO2_BASE, LCD_DC_PIN, true);
        lpspi_set_frame_bits(LPSPI4_BASE, 16);
        for row in 0..7u16 {
            for _sy in 0..s {
                for col in 0..6u16 {
                    let on = col < 5 && ((glyph[col as usize] >> row) & 1) != 0;
                    let pix = if on { fg } else { bg }.swap_bytes() as u32;
                    for _sx in 0..s {
                        let _ = lpspi_transfer_word(LPSPI4_BASE, pix);
                    }
                }
            }
        }
        lpspi_wait_idle(LPSPI4_BASE);
        lpspi_set_frame_bits(LPSPI4_BASE, 8);
    }
}

/// Renders an ASCII byte slice starting at `(x, y)`, advancing `6*scale` pixels per char.
pub unsafe fn lcd_draw_bytes(mut x: u16, y: u16, bytes: &[u8], fg: u16, bg: u16, scale: u8) {
    let step = 6 * scale.max(1) as u16;
    for &b in bytes {
        if x + step > LCD_WIDTH {
            break;
        }
        unsafe { lcd_draw_char(x, y, b, fg, bg, scale) };
        x += step;
    }
}

const SPLASH_OBSIDIAN_BG: u16 = rgb565(11, 13, 16);
const SPLASH_ORANGE_PULSE: u16 = rgb565(242, 84, 27);
const SPLASH_ORANGE_DIM: u16 = rgb565(74, 29, 14);
const SPLASH_WORDMARK_FG: u16 = rgb565(243, 245, 247);
const SPLASH_SLATE_VER: u16 = rgb565(124, 133, 145);
const SPLASH_TRACK_BG: u16 = rgb565(28, 33, 40);

unsafe fn lcd_fb_fill_circle(fb: &mut [u16], cx: i32, cy: i32, r: i32, color: u16) {
    let pix = color.swap_bytes();
    let r2 = r * r;
    let stride = LCD_WIDTH as usize;
    let mut dy = -r;
    while dy <= r {
        let py = cy + dy;
        if py >= 0 && py < LCD_HEIGHT as i32 {
            let mut dx = 0i32;
            while (dx + 1) * (dx + 1) + dy * dy <= r2 {
                dx += 1;
            }
            let x0 = (cx - dx).max(0) as usize;
            let x1 = (cx + dx).min(LCD_WIDTH as i32 - 1) as usize;
            if x0 <= x1 {
                let row_off = (py as usize) * stride;
                fb[row_off + x0..=row_off + x1].fill(pix);
            }
        }
        dy += 1;
    }
}

unsafe fn lcd_fb_draw_thick_segment_stream(
    fb: &mut [u16],
    x0: u16,
    y0: u16,
    x1: u16,
    y1: u16,
    radius: i32,
    core_col: u16,
    aa_col: u16,
) {
    let dx = x1 as i32 - x0 as i32;
    let dy = y1 as i32 - y0 as i32;
    let steps = dx.abs().max(dy.abs()).max(1);
    let pad = (radius + 1) as u16;
    let bx0 = x0.min(x1).saturating_sub(pad);
    let by0 = y0.min(y1).saturating_sub(pad);
    let bx1 = x0.max(x1).saturating_add(pad).min(LCD_WIDTH - 1);
    let by1 = y0.max(y1).saturating_add(pad).min(LCD_HEIGHT - 1);
    // Subtle anti-aliased halo pass before crisp core stroke in LCD_FB
    for i in 0..=steps {
        let px = x0 as i32 + (dx * i + steps / 2) / steps;
        let py = y0 as i32 + (dy * i + steps / 2) / steps;
        unsafe { lcd_fb_fill_circle(fb, px, py, radius + 1, aa_col) };
    }
    for i in 0..=steps {
        let px = x0 as i32 + (dx * i + steps / 2) / steps;
        let py = y0 as i32 + (dy * i + steps / 2) / steps;
        unsafe { lcd_fb_fill_circle(fb, px, py, radius, core_col) };
    }
    unsafe { lcd_stream_fb_rect(bx0, by0, bx1, by1) };
}

/// Draws the matte-obsidian + orange pulse `OpenGP150` splash smoothly via `LCD_FB`
/// bursts with brisk ~280 ms pulse trace (zero per-glyph SPI TCR glitches).
pub unsafe fn lcd_draw_boot_splash_init(ver_str: &[u8]) {
    let pts = opengp150_core::scale_splash_pulse(18, 56, 104, 104);
    unsafe {
        let fb = LCD_FB.get_mut();
        fb.fill(SPLASH_OBSIDIAN_BG.swap_bytes());
        lcd_stream_fb_rect(0, 0, LCD_WIDTH - 1, LCD_HEIGHT - 1);

        // Subtle 2 px dim trace rail across pulse span before animation
        {
            let mut sink = FbSink::new(fb);
            let rail_x0 = pts[0].0;
            let rail_y0 = pts[0].1.saturating_sub(1);
            let rail_x1 = pts[6].0.saturating_sub(1).min(LCD_WIDTH - 1);
            let rail_y1 = rail_y0.saturating_add(1).min(LCD_HEIGHT - 1);
            sink.fill_solid(rail_x0, rail_y0, rail_x1, rail_y1, SPLASH_ORANGE_DIM);
            lcd_stream_fb_rect(rail_x0, rail_y0, rail_x1, rail_y1);
        }
        for seg in 0..6 {
            let (ax, ay) = pts[seg];
            let (bx, by) = pts[seg + 1];
            lcd_fb_draw_thick_segment_stream(
                fb,
                ax,
                ay,
                bx,
                by,
                2,
                SPLASH_ORANGE_PULSE,
                SPLASH_ORANGE_DIM,
            );
            delay_ms(45);
        }
        // Horizontal bold OpenGP150 lockup composed into LCD_FB and burst atomically
        let word = b"OpenGP150";
        let wx = 112u16;
        let wy = 97u16;
        {
            let mut sink = FbSink::new(fb);
            let mut cx = wx;
            for &b in word {
                sink.draw_char(cx, wy, b, SPLASH_WORDMARK_FG, SPLASH_OBSIDIAN_BG, 3);
                cx += 18;
            }
        }
        lcd_stream_fb_rect(wx, wy, wx + (word.len() as u16) * 18 - 1, wy + 20);

        // Centered version string near bottom + 2 px dark track
        let total_chars = (ver_str.len() + 1).min(24) as u16;
        let vx = (LCD_WIDTH.saturating_sub(total_chars * 6)) / 2;
        {
            let mut sink = FbSink::new(fb);
            sink.draw_char(vx, 192, b'v', SPLASH_SLATE_VER, SPLASH_OBSIDIAN_BG, 1);
            let mut cx = vx + 6;
            for &b in ver_str.iter().take(23) {
                if cx + 6 > LCD_WIDTH {
                    break;
                }
                sink.draw_char(cx, 192, b, SPLASH_SLATE_VER, SPLASH_OBSIDIAN_BG, 1);
                cx += 6;
            }
            sink.fill_solid(60, 212, 259, 213, SPLASH_TRACK_BG);
        }
        lcd_stream_fb_rect(vx, 192, (vx + total_chars * 6 - 1).min(LCD_WIDTH - 1), 198);
        lcd_stream_fb_rect(60, 212, 259, 213);
    }
}

/// Advances the bottom 2 px orange boot progress hairline cleanly without redrawing logo.
pub unsafe fn lcd_draw_boot_progress(pct: u8) {
    let fill_w = (((pct.min(100) as u32) * 200) / 100).max(2) as u16;
    unsafe { lcd_draw_rect(60, 212, fill_w, 2, SPLASH_ORANGE_PULSE) };
}


pub use opengp150_core::lcd_ui::{
    DRUM_MENU_ITEMS, EXP_MENU_ITEMS, GLOBAL_CATEGORY_COUNT, GLOBAL_EQ_MENU_ITEMS,
    HELP_GUIDE_PAGES, LcdNavState, LcdSink, LcdUiState, QUICK_KNOB_MENU_ITEMS, QuickKnobTarget,
    QuickKnobView, UiPage, UiRenderCache, build_custom_quick_knobs, global_category_items,
    global_subpage_item_idx, global_subpage_item_scroll, render_ui_frame,
    resolve_quick_knob_target, step_valid_quick_knob_target,
};

static LCD_TE_COUNT: AtomicU32 = AtomicU32::new(0);

/// Called from `GPIO1_0_15_IRQHandler` on ST7789V TE rising edge.
#[inline(always)]
pub fn notify_te_irq() {
    LCD_TE_COUNT.fetch_add(1, Ordering::Release);
}

#[unsafe(link_section = ".sdram_bss")]
static LCD_FB: SpiSyncCell<[u16; (LCD_WIDTH as usize) * (LCD_HEIGHT as usize)]> =
    SpiSyncCell::new([0; (LCD_WIDTH as usize) * (LCD_HEIGHT as usize)]);

/// Bounded wait for next ST7789V TE rising edge to prevent mid-scan tearing.
unsafe fn wait_te_vsync_bounded(max_ms: u32) {
    let start_te = LCD_TE_COUNT.load(Ordering::Acquire);
    if start_te == 0 {
        return;
    }
    let cpu_hz = crate::clocks::current_cpu_hz().max(24_000_000);
    let max_cyc = (cpu_hz / 1_000).saturating_mul(max_ms);
    let dwt_on = unsafe { (mmio_read32(0xE000_1000) & 1) != 0 };
    if dwt_on {
        let t0 = unsafe { crate::hal::dwt_cyccnt() };
        while LCD_TE_COUNT.load(Ordering::Acquire) == start_te
            && unsafe { crate::hal::dwt_cyccnt() }.wrapping_sub(t0) < max_cyc
        {
            core::hint::spin_loop();
        }
    } else {
        let max_iter = (cpu_hz / 4_000).saturating_mul(max_ms);
        let mut i = 0u32;
        while LCD_TE_COUNT.load(Ordering::Acquire) == start_te && i < max_iter {
            core::hint::spin_loop();
            i += 1;
        }
    }
}

/// Streams a pre-swapped RGB565 rectangle from `LCD_FB` to ST7789V GRAM using fast
/// 16-bit TX-only FIFO bursting (`RXMSK=1`, `TXWATER=8`).
unsafe fn lcd_stream_fb_rect(x0: u16, y0: u16, x1: u16, y1: u16) {
    if x0 > x1 || y0 > y1 || x1 >= LCD_WIDTH || y1 >= LCD_HEIGHT {
        return;
    }
    let fb = unsafe { LCD_FB.get_mut() };
    let stride = LCD_WIDTH as usize;
    unsafe {
        lcd_set_window(x0, y0, x1, y1);
        lcd_cmd(0x2C);
        gpio_write_pin(GPIO2_BASE, LCD_DC_PIN, true);
        lpspi_wait_idle(LPSPI4_BASE);
        let old_tcr = mmio_read32(LPSPI4_BASE + LPSPI_TCR);
        mmio_write32(LPSPI4_BASE + LPSPI_FCR, 8);
        mmio_write32(
            LPSPI4_BASE + LPSPI_TCR,
            (old_tcr & !(0xFFF | (7 << 18) | (1 << 21))) | 15 | LPSPI_TCR_RXMSK,
        );
        let mut y = y0 as usize;
        let y_end = y1 as usize;
        let x_start = x0 as usize;
        let x_end = x1 as usize;
        let mut stalled = false;
        while y <= y_end && !stalled {
            let row_off = y * stride;
            let mut x = x_start;
            while x <= x_end {
                let pix = fb[row_off + x];
                let mut ok = false;
                for _ in 0..200_000u32 {
                    if (mmio_read32(LPSPI4_BASE + LPSPI_SR) & 1) != 0 {
                        ok = true;
                        break;
                    }
                    core::hint::spin_loop();
                }
                if !ok {
                    stalled = true;
                    break;
                }
                mmio_write32(LPSPI4_BASE + LPSPI_TDR, pix as u32);
                x += 1;
            }
            y += 1;
        }
        lpspi_wait_idle(LPSPI4_BASE);
        mmio_write32(LPSPI4_BASE + LPSPI_FCR, 0);
        mmio_modify32(LPSPI4_BASE + LPSPI_CR, |cr| cr | (1 << 8) | (1 << 9)); // RTF | RRF
        dsb();
        mmio_write32(LPSPI4_BASE + LPSPI_TCR, old_tcr & !(0xF << 18));
        mmio_write32(LPSPI4_BASE + LPSPI_SR, 0x3F00);
        lpspi_wait_idle(LPSPI4_BASE);
    }
}

const FB_BANDS: usize = 8;
const FB_BAND_H: u16 = 30; // 8 * 30 = 240 px

struct FbSink<'a> {
    fb: &'a mut [u16; (LCD_WIDTH as usize) * (LCD_HEIGHT as usize)],
    band_dirty: [bool; FB_BANDS],
    bx0: [u16; FB_BANDS],
    by0: [u16; FB_BANDS],
    bx1: [u16; FB_BANDS],
    by1: [u16; FB_BANDS],
}

impl<'a> FbSink<'a> {
    fn new(fb: &'a mut [u16; (LCD_WIDTH as usize) * (LCD_HEIGHT as usize)]) -> Self {
        Self {
            fb,
            band_dirty: [false; FB_BANDS],
            bx0: [LCD_WIDTH; FB_BANDS],
            by0: [LCD_HEIGHT; FB_BANDS],
            bx1: [0; FB_BANDS],
            by1: [0; FB_BANDS],
        }
    }

    #[inline(never)]
    fn mark_dirty(&mut self, x0: u16, y0: u16, x1: u16, y1: u16) {
        if x0 > x1 || y0 > y1 || x0 >= LCD_WIDTH || y0 >= LCD_HEIGHT {
            return;
        }
        let cx1 = x1.min(LCD_WIDTH - 1);
        let cy1 = y1.min(LCD_HEIGHT - 1);
        let b0 = (y0 / FB_BAND_H) as usize;
        let b1 = ((cy1 / FB_BAND_H) as usize).min(FB_BANDS - 1);
        for b in b0..=b1 {
            let band_top = (b as u16) * FB_BAND_H;
            let band_bot = band_top + FB_BAND_H - 1;
            let ry0 = y0.max(band_top);
            let ry1 = cy1.min(band_bot);
            if !self.band_dirty[b] {
                self.band_dirty[b] = true;
                self.bx0[b] = x0;
                self.by0[b] = ry0;
                self.bx1[b] = cx1;
                self.by1[b] = ry1;
            } else {
                self.bx0[b] = self.bx0[b].min(x0);
                self.by0[b] = self.by0[b].min(ry0);
                self.bx1[b] = self.bx1[b].max(cx1);
                self.by1[b] = self.by1[b].max(ry1);
            }
        }
    }
}

impl LcdSink for FbSink<'_> {
    #[inline(never)]
    fn fill_solid(&mut self, x0: u16, y0: u16, x1: u16, y1: u16, color: u16) {
        if x0 > x1 || y0 > y1 || x0 >= LCD_WIDTH || y0 >= LCD_HEIGHT {
            return;
        }
        let cx1 = x1.min(LCD_WIDTH - 1);
        let cy1 = y1.min(LCD_HEIGHT - 1);
        let pix = color.swap_bytes();
        let stride = LCD_WIDTH as usize;
        let mut y = y0 as usize;
        let y_end = cy1 as usize;
        let x_start = x0 as usize;
        let x_end = cx1 as usize;
        while y <= y_end {
            let row_off = y * stride;
            self.fb[row_off + x_start..=row_off + x_end].fill(pix);
            y += 1;
        }
        self.mark_dirty(x0, y0, cx1, cy1);
    }

    #[inline(never)]
    fn draw_char(&mut self, x: u16, y: u16, ch: u8, fg: u16, bg: u16, scale: u8) {
        let s = scale.max(1) as u16;
        let cell_w = 6 * s;
        let cell_h = 7 * s;
        if x + cell_w > LCD_WIDTH || y + cell_h > LCD_HEIGHT {
            return;
        }
        let idx = if (0x20..=0x7E).contains(&ch) {
            (ch - 0x20) as usize
        } else {
            0
        };
        let glyph = &FONT_5X7[idx];
        let fg_sw = fg.swap_bytes();
        let bg_sw = bg.swap_bytes();
        let stride = LCD_WIDTH as usize;
        for row in 0..7u16 {
            let py_base = (y + row * s) as usize;
            for col in 0..6u16 {
                let on = col < 5 && ((glyph[col as usize] >> row) & 1) != 0;
                let pix = if on { fg_sw } else { bg_sw };
                let px_base = (x + col * s) as usize;
                for sy in 0..s as usize {
                    let row_off = (py_base + sy) * stride;
                    self.fb[row_off + px_base..row_off + px_base + s as usize].fill(pix);
                }
            }
        }
        self.mark_dirty(x, y, x + cell_w - 1, y + cell_h - 1);
    }

    #[inline(never)]
    fn draw_icon_16x12(&mut self, x: u16, y: u16, icon: &[u16; 12], fg: u16, bg: u16) {
        if x + 16 > LCD_WIDTH || y + 12 > LCD_HEIGHT {
            return;
        }
        let fg_sw = fg.swap_bytes();
        let bg_sw = bg.swap_bytes();
        let stride = LCD_WIDTH as usize;
        for (ry, &row) in icon.iter().enumerate() {
            let row_off = (y as usize + ry) * stride + x as usize;
            for col in 0..16usize {
                let on = ((row >> (15 - col)) & 1) != 0;
                self.fb[row_off + col] = if on { fg_sw } else { bg_sw };
            }
        }
        self.mark_dirty(x, y, x + 15, y + 11);
    }
}

#[unsafe(link_section = ".sdram_bss")]
static UI_RENDER_CACHE: SpiSyncCell<UiRenderCache> = SpiSyncCell::new(UiRenderCache::new());

struct PendingLcdBands {
    band_dirty: [bool; FB_BANDS],
    bx0: [u16; FB_BANDS],
    by0: [u16; FB_BANDS],
    bx1: [u16; FB_BANDS],
    by1: [u16; FB_BANDS],
    need_te: bool,
}

impl PendingLcdBands {
    const fn new() -> Self {
        Self {
            band_dirty: [false; FB_BANDS],
            bx0: [LCD_WIDTH; FB_BANDS],
            by0: [LCD_HEIGHT; FB_BANDS],
            bx1: [0; FB_BANDS],
            by1: [0; FB_BANDS],
            need_te: false,
        }
    }

    fn clear(&mut self) {
        self.band_dirty = [false; FB_BANDS];
        self.bx0 = [LCD_WIDTH; FB_BANDS];
        self.by0 = [LCD_HEIGHT; FB_BANDS];
        self.bx1 = [0; FB_BANDS];
        self.by1 = [0; FB_BANDS];
        self.need_te = false;
    }

    fn merge_from(&mut self, sink: &FbSink<'_>) -> u32 {
        let mut added_px = 0u32;
        for b in 0..FB_BANDS {
            if !sink.band_dirty[b] {
                continue;
            }
            let w = (sink.bx1[b].saturating_sub(sink.bx0[b]) as u32) + 1;
            let h = (sink.by1[b].saturating_sub(sink.by0[b]) as u32) + 1;
            added_px = added_px.saturating_add(w * h);
            if !self.band_dirty[b] {
                self.band_dirty[b] = true;
                self.bx0[b] = sink.bx0[b];
                self.by0[b] = sink.by0[b];
                self.bx1[b] = sink.bx1[b];
                self.by1[b] = sink.by1[b];
            } else {
                self.bx0[b] = self.bx0[b].min(sink.bx0[b]);
                self.by0[b] = self.by0[b].min(sink.by0[b]);
                self.bx1[b] = self.bx1[b].max(sink.bx1[b]);
                self.by1[b] = self.by1[b].max(sink.by1[b]);
            }
        }
        added_px
    }
}

#[unsafe(link_section = ".sdram_bss")]
static LCD_PENDING_BANDS: SpiSyncCell<PendingLcdBands> = SpiSyncCell::new(PendingLcdBands::new());

/// Initializes `.sdram_bss` `UI_RENDER_CACHE` (`Option<CachedUiState>`) and pending bands at boot.
pub unsafe fn reset_ui_cache() {
    unsafe {
        UI_RENDER_CACHE.get_mut().invalidate();
        LCD_PENDING_BANDS.get_mut().clear();
    }
}

/// Flushes at most 2 consecutive dirty bands (`<= 60` rows, `<= 19,200 px`) from `LCD_FB` over
/// LPSPI4 so USB-MIDI RX and footswitch scans always interleave cleanly during large redraws.
/// Returns `true` if more dirty bands remain queued.
pub unsafe fn lcd_flush_pending_slice() -> bool {
    let pending = unsafe { LCD_PENDING_BANDS.get_mut() };
    let Some(first) = pending.band_dirty.iter().position(|&d| d) else {
        pending.need_te = false;
        return false;
    };
    if pending.need_te {
        pending.need_te = false;
        unsafe { wait_te_vsync_bounded(8) };
    }
    let x0 = pending.bx0[first];
    let x1 = pending.bx1[first];
    let y0 = pending.by0[first];
    let mut y1 = pending.by1[first];
    pending.band_dirty[first] = false;
    pending.bx0[first] = LCD_WIDTH;
    pending.by0[first] = LCD_HEIGHT;
    pending.bx1[first] = 0;
    pending.by1[first] = 0;

    let next = first + 1;
    if next < FB_BANDS
        && pending.band_dirty[next]
        && pending.bx0[next] == x0
        && pending.bx1[next] == x1
        && pending.by0[next] <= y1.saturating_add(1)
    {
        y1 = pending.by1[next];
        pending.band_dirty[next] = false;
        pending.bx0[next] = LCD_WIDTH;
        pending.by0[next] = LCD_HEIGHT;
        pending.bx1[next] = 0;
        pending.by1[next] = 0;
    }

    unsafe { lcd_stream_fb_rect(x0, y0, x1, y1) };
    pending.band_dirty.iter().any(|&d| d)
}

/// Renders the shared `opengp150_core::lcd_ui` frame into the SDRAM shadow framebuffer,
/// merges dirty bands into `LCD_PENDING_BANDS`, and flushes one bounded LPSPI4 slice.
/// Returns `true` if additional dirty bands remain to be flushed on subsequent main-loop ticks.
pub unsafe fn lcd_render_status(state: &LcdUiState<'_>, full_clear: bool) -> bool {
    let fb = unsafe { LCD_FB.get_mut() };
    let mut sink = FbSink::new(fb);
    let cache = unsafe { UI_RENDER_CACHE.get_mut() };
    render_ui_frame(&mut sink, cache, state, full_clear);

    let pending = unsafe { LCD_PENDING_BANDS.get_mut() };
    let added_px = pending.merge_from(&sink);
    if added_px == 0 && !pending.band_dirty.iter().any(|&d| d) {
        return false;
    }
    if added_px >= 2048 {
        pending.need_te = true;
    }
    unsafe { lcd_flush_pending_slice() }
}
