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
            (tcr & !0xFFF) | (bits.saturating_sub(1) as u32 & 0xFFF)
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

/// Initializes ST7789V 320x240 display over `LPSPI4` (66 MHz), `GPIO2[7]` reset, `GPIO2[1]` DC & `GPIO1[9]` TE (`FUN_0002fa68` + `FUN_0002fbf0`).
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
        lpspi_init(LPSPI4_BASE, true, 66_000_000, 8, false, false);
        edma::route_channel(LPSPI4_RX_CH, LPSPI4_DMAMUX_RX, false);
        edma::route_channel(LPSPI4_TX_CH, LPSPI4_DMAMUX_TX, false);

        // TE IRQ on `GPIO1[9]` rising edge (`NVIC IRQ 80`)
        gpio_enable_rising_irq(GPIO1_BASE, LCD_TE_PIN);
        nvic_enable_irq(GPIO1_COMBINED_0_15_IRQ, 2, 0);

        // Reset pulse (`FUN_0002fb88`) + ST7789V datasheet >=120 ms warm-reset recovery from Sleep Out
        gpio_write_pin(GPIO2_BASE, LCD_RESET_PIN, true);
        delay_ms(2);
        gpio_write_pin(GPIO2_BASE, LCD_RESET_PIN, false);
        delay_ms(12);
        gpio_write_pin(GPIO2_BASE, LCD_RESET_PIN, true);
        delay_ms(125);

        lcd_cmd(0x11); // SLPOUT
        delay_ms(10);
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
        delay_ms(50);
        lcd_cmd(0x29); // DISPON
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

/// Fills rectangle `[x0..=x1, y0..=y1]` with solid RGB565 pixel `color`.
pub unsafe fn lcd_fill_solid(x0: u16, y0: u16, x1: u16, y1: u16, color: u16) {
    let w = (x1.saturating_sub(x0) as u32) + 1;
    let h = (y1.saturating_sub(y0) as u32) + 1;
    let count = w * h;
    unsafe {
        lcd_set_window(x0, y0, x1, y1);
        lcd_cmd(0x2C);
        gpio_write_pin(GPIO2_BASE, LCD_DC_PIN, true);
        lpspi_set_frame_bits(LPSPI4_BASE, 16);
        let wire_color = color.swap_bytes() as u32;
        for _ in 0..count {
            let _ = lpspi_transfer_word(LPSPI4_BASE, wire_color);
        }
        lpspi_wait_idle(LPSPI4_BASE);
        lpspi_set_frame_bits(LPSPI4_BASE, 8);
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
    const MCTRL: usize = FLEXPWM2_BASE + 0x188;
    const FSTS: usize = FLEXPWM2_BASE + 0x18E;

    let period: u16 = BACKLIGHT_PWM_PERIOD;
    let half = period / 2;
    let pct = duty_percent.clamp(10, 100) as u32;

    unsafe {
        mmio_modify16(MCTRL, |m| (m & !0x0100) | (1 << 4)); // Stop RUN(0), set CLDOK(0)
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

unsafe fn lcd_fill_circle(cx: i32, cy: i32, r: i32, color: u16) {
    let r2 = r * r;
    let mut dy = -r;
    while dy <= r {
        let py = cy + dy;
        if py >= 0 && py < LCD_HEIGHT as i32 {
            let mut dx = 0i32;
            while (dx + 1) * (dx + 1) + dy * dy <= r2 {
                dx += 1;
            }
            let x0 = (cx - dx).max(0) as u16;
            let x1 = (cx + dx).min(LCD_WIDTH as i32 - 1) as u16;
            if x0 <= x1 {
                unsafe { lcd_fill_solid(x0, py as u16, x1, py as u16, color) };
            }
        }
        dy += 1;
    }
}

unsafe fn lcd_draw_thick_segment(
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
    // Subtle anti-aliased halo pass before crisp core stroke
    for i in 0..=steps {
        let px = x0 as i32 + (dx * i + steps / 2) / steps;
        let py = y0 as i32 + (dy * i + steps / 2) / steps;
        unsafe { lcd_fill_circle(px, py, radius + 1, aa_col) };
    }
    for i in 0..=steps {
        let px = x0 as i32 + (dx * i + steps / 2) / steps;
        let py = y0 as i32 + (dy * i + steps / 2) / steps;
        unsafe { lcd_fill_circle(px, py, radius, core_col) };
    }
}

/// Draws the matte-obsidian + orange pulse `OpenGP150` splash with brisk ~280 ms pulse trace.
pub unsafe fn lcd_draw_boot_splash_init(ver_str: &[u8]) {
    let pts = opengp150_core::scale_splash_pulse(18, 56, 104, 104);
    unsafe {
        // Subtle 2 px dim trace rail across pulse span before animation
        lcd_draw_rect(pts[0].0, pts[0].1.saturating_sub(1), pts[6].0 - pts[0].0, 2, SPLASH_ORANGE_DIM);
        for seg in 0..6 {
            let (ax, ay) = pts[seg];
            let (bx, by) = pts[seg + 1];
            lcd_draw_thick_segment(ax, ay, bx, by, 2, SPLASH_ORANGE_PULSE, SPLASH_ORANGE_DIM);
            delay_ms(45);
        }
        // Horizontal bold OpenGP150 lockup (two-pass crisp 3x bitmap weight + highlight)
        lcd_draw_bytes(112, 97, b"OpenGP150", SPLASH_WORDMARK_FG, SPLASH_OBSIDIAN_BG, 3);

        // Centered version string near bottom + 2 px dark track
        let total_chars = (ver_str.len() + 1).min(24) as u16;
        let vx = (LCD_WIDTH.saturating_sub(total_chars * 6)) / 2;
        lcd_draw_char(vx, 192, b'v', SPLASH_SLATE_VER, SPLASH_OBSIDIAN_BG, 1);
        lcd_draw_bytes(vx + 6, 192, ver_str, SPLASH_SLATE_VER, SPLASH_OBSIDIAN_BG, 1);
        lcd_draw_rect(60, 212, 200, 2, SPLASH_TRACK_BG);
    }
}

/// Advances the bottom 2 px orange boot progress hairline cleanly without redrawing logo.
pub unsafe fn lcd_draw_boot_progress(pct: u8) {
    let fill_w = (((pct.min(100) as u32) * 200) / 100).max(2) as u16;
    unsafe { lcd_draw_rect(60, 212, fill_w, 2, SPLASH_ORANGE_PULSE) };
}

/// Active on-device LCD page.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum UiPage {
    Home,
    BlockParams,
    EditChain,
    GlobalMenu,
    GlobalEqMenu,
    ExpMenu,
    StompGig,
    Looper,
    DrumMenu,
    HelpGuide,
    SavePrompt,
}

pub const GLOBAL_MENU_ITEMS: usize = 25;
pub const GLOBAL_EQ_MENU_ITEMS: usize = 18;
pub const EXP_MENU_ITEMS: usize = 14;
pub const DRUM_MENU_ITEMS: usize = 6;
pub const HELP_GUIDE_PAGES: u8 = 5;

/// Snapshot passed to the ST7789V status UI renderer.
pub struct LcdUiState<'a> {
    pub slot: u16,
    pub preset_name: &'a [u8],
    pub active_mask: u16,
    pub empty_mask: u16,
    pub amp_mix_mask: u16,
    pub amp_mix_active: bool,
    pub order: &'a [u8; 12],
    pub block_categories: &'a [u8; 12],
    pub block_routes: &'a [u8; 12],
    pub sample_rate: u32,
    pub usb_configured: bool,
    pub cpu_pct: u8,
    pub dsp_warn: u8, // 0=ok, 1=amber (high CPU), 2=red (critical CPU/overrun)
    pub tuner_enabled: bool,
    pub tuner_midi_note: u8,
    pub tuner_octave: i8,
    pub tuner_cents: i8,
    pub drum_enabled: bool,
    pub drum_bpm: u8,
    pub drum_style: u8,
    pub drum_subdivision: u8,
    pub drum_volume: u8,
    pub drum_sync: bool,
    pub drum_cursor: u8,
    pub bootloader_mode: bool,
    pub page: UiPage,
    pub selected_block: u8,
    pub selected_effect_id: u32,
    pub selected_model_label: &'a [u8; 24],
    pub block_params: &'a [f32; opengp150_core::MAX_SLOT_PARAMS],
    pub param_cursor: u8,
    pub param_scroll: u8,
    pub param_editing: bool,
    pub global: &'a opengp150_core::GlobalSettings,
    pub global_cursor: u8,
    pub global_eq_cursor: u8,
    pub exp_cursor: u8,
    pub exp_pct: u8,
    pub exp_raw: u16,
    pub exp2_pct: u8,
    pub exp2_raw: u16,
    pub exp_cal_step: u8,
    pub exp_cal_target: u8,
    pub exp_draft_dirty: bool,
    pub save_banner: bool,
    pub bt_active: bool,
    pub save_name: &'a [u8; 16],
    pub save_cursor: u8,
    pub meter_level: u8,
    pub meter_clip: bool,
    pub preset_dirty: bool,
    /// Active dynamics Gain Reduction in tenths of dB (`0..=300` = `0.0..=-30.0 dB`).
    pub gr_db_x10: u16,
    pub battery_pct: u8,
    pub battery_charging: bool,
    pub stomp_active_mask: u16,
    pub midi_learn_active: bool,
    pub clock_bpm: u16,
    pub midi_cfg: &'a opengp150_core::midi::PresetMidiConfig,
    /// Active OTA firmware update progress (`0..=100`, where `100` means verified & rebooting).
    pub ota_pct: Option<u8>,
    pub active_scene: u8,
    pub looper: opengp150_core::looper::LooperStatus,
    pub cpu_guard_banner: bool,
    pub stomp_help_open: bool,
    pub help_page: u8,
}

/// Dims an RGB565 color to ~37% brightness for bypassed block styling.
pub const fn dim_rgb565(c: u16) -> u16 {
    let r = (((c >> 11) & 0x1F) * 3) >> 3;
    let g = (((c >> 5) & 0x3F) * 3) >> 3;
    let b = ((c & 0x1F) * 3) >> 3;
    (r << 11) | (g << 5) | b
}

/// Flash-resident 16x12 1-bit monochrome vector glyphs (`0..11` = PRE..VOL, `12` = Amp Mix, `13` = Empty).
#[rustfmt::skip]
const BLOCK_ICONS_16X12: [[u16; 12]; 14] = [
    // 0: PRE / Comp (compression knee + threshold floor)
    [0x000C, 0x001C, 0x0030, 0x0060, 0x00C0, 0x0380, 0x0400, 0x0800, 0x1000, 0x2000, 0x4000, 0x7FFE],
    // 1: WAH (resonant rocker curve)
    [0x07E0, 0x0FF0, 0x1818, 0x300C, 0x300C, 0x6006, 0x6006, 0x0000, 0x7FFE, 0x7FFE, 0x3FFC, 0x1FF8],
    // 2: DST / Drive (stomp pedal + clipped square wave)
    [0x3FFC, 0x4002, 0x40F2, 0x4092, 0x4E92, 0x489E, 0x4002, 0x4002, 0x4182, 0x4182, 0x4002, 0x3FFC],
    // 3: NAM (neural amp head + core node)
    [0x7FFE, 0x8001, 0x9999, 0x8001, 0xFFFF, 0x8181, 0x83C1, 0x87E1, 0x83C1, 0x8181, 0x8001, 0x7FFE],
    // 4: AMP (tube amp head + knobs + grille)
    [0x7FFE, 0x8001, 0xAD55, 0x8001, 0xFFFF, 0x8001, 0xBFFD, 0x8001, 0xBFFD, 0x8001, 0xBFFD, 0x7FFE],
    // 5: NR / Gate (steep downward gate knee)
    [0x0000, 0x003E, 0x0040, 0x0080, 0x0300, 0x0400, 0x0800, 0x1000, 0x7E00, 0x0000, 0x7FFE, 0x0000],
    // 6: CAB / IR (speaker cab + concentric cone)
    [0x7FFE, 0x8001, 0x83C1, 0x8421, 0x8991, 0x8991, 0x8991, 0x8421, 0x83C1, 0x8001, 0x4002, 0x7FFE],
    // 7: EQ (3 vertical fader sliders)
    [0x2108, 0x7108, 0x211C, 0x2108, 0x2388, 0x2108, 0x2108, 0x211C, 0x7108, 0x2108, 0x2108, 0x2108],
    // 8: MOD (sine wave)
    [0x0000, 0x0E00, 0x1100, 0x2080, 0x2080, 0x4040, 0x8020, 0x0021, 0x0012, 0x000C, 0x0000, 0x0000],
    // 9: DLY (overlapping echo circles)
    [0x0000, 0x3C00, 0x4200, 0x81C0, 0x8220, 0x8418, 0x8424, 0x4224, 0x3C18, 0x0000, 0x0000, 0x0000],
    // 10: RVB (3D wireframe room cube)
    [0x0FF8, 0x1808, 0x2808, 0x7FF8, 0x4810, 0x4820, 0x4FE0, 0x4420, 0x4220, 0x7FE0, 0x0000, 0x0000],
    // 11: VOL (ascending volume wedge)
    [0x0000, 0x0006, 0x001E, 0x007E, 0x01FE, 0x07FE, 0x1FFE, 0x7FFE, 0x0000, 0x7FFE, 0x0000, 0x0000],
    // 12: AMP MIX (dual parallel split/rejoin)
    [0x0000, 0x07E0, 0x0810, 0x1008, 0xE007, 0x0000, 0xE007, 0x1008, 0x0810, 0x07E0, 0x0000, 0x0000],
    // 13: EMPTY (+ subtle crosshair)
    [0x0000, 0x0000, 0x0000, 0x0180, 0x0180, 0x07E0, 0x07E0, 0x0180, 0x0180, 0x0000, 0x0000, 0x0000],
];

unsafe fn lcd_draw_icon_16x12(x: u16, y: u16, icon: &[u16; 12], fg: u16, bg: u16) {
    if x + 16 > LCD_WIDTH || y + 12 > LCD_HEIGHT {
        return;
    }
    let fg_w = fg.swap_bytes() as u32;
    let bg_w = bg.swap_bytes() as u32;
    unsafe {
        lcd_set_window(x, y, x + 15, y + 11);
        lcd_cmd(0x2C);
        gpio_write_pin(GPIO2_BASE, LCD_DC_PIN, true);
        lpspi_set_frame_bits(LPSPI4_BASE, 16);
        for &row in icon {
            for col in 0..16u16 {
                let on = ((row >> (15 - col)) & 1) != 0;
                let _ = lpspi_transfer_word(LPSPI4_BASE, if on { fg_w } else { bg_w });
            }
        }
        lpspi_wait_idle(LPSPI4_BASE);
        lpspi_set_frame_bits(LPSPI4_BASE, 8);
    }
}

fn format_u16_pad(val: u16, buf: &mut [u8], digits: usize) {
    let mut v = val;
    for i in (0..digits).rev() {
        buf[i] = b'0' + (v % 10) as u8;
        v /= 10;
    }
}

fn format_i32_right(val: i32, buf: &mut [u8]) {
    buf.fill(b' ');
    let neg = val < 0;
    let mut v = val.unsigned_abs();
    let mut pos = buf.len();
    loop {
        if pos == 0 {
            break;
        }
        pos -= 1;
        buf[pos] = b'0' + (v % 10) as u8;
        v /= 10;
        if v == 0 {
            break;
        }
    }
    if neg && pos > 0 {
        buf[pos - 1] = b'-';
    }
}

fn copy_label(dst: &mut [u8], src: &[u8]) {
    dst.fill(b' ');
    let n = dst.len().min(src.len());
    dst[..n].copy_from_slice(&src[..n]);
}

unsafe fn draw_box_outline(x: u16, y: u16, w: u16, h: u16, t: u16, col: u16) {
    unsafe {
        lcd_draw_rect(x, y, w, t, col);
        lcd_draw_rect(x, y + h - t, w, t, col);
        lcd_draw_rect(x, y, t, h, col);
        lcd_draw_rect(x + w - t, y, t, h, col);
    }
}

unsafe fn draw_h_bar(x: u16, y: u16, w: u16, h: u16, fill_w: u16, fill_col: u16, empty_col: u16) {
    let fw = fill_w.min(w);
    unsafe {
        if fw > 0 {
            lcd_draw_rect(x, y, fw, h, fill_col);
        }
        if fw < w {
            lcd_draw_rect(x + fw, y, w - fw, h, empty_col);
        }
    }
}

/// Draws the live stereo audio meter bar (`x = 12..146`) and CLIP/LIVE badge inside the Home bottom deck.
#[allow(clippy::too_many_arguments)]
unsafe fn draw_audio_meter_bar(
    level: u8,
    clip: bool,
    draw_badge: bool,
    green: u16,
    amber: u16,
    red: u16,
    dim_pill: u16,
    card_bg: u16,
    white: u16,
    muted: u16,
) {
    // Track span: x = 12..146 (134 px): 0..94 green, 94..122 amber, 122..134 red.
    let fill = ((level.min(100) as u16) * 134) / 100;
    let fill_green = fill.min(94);
    let fill_amber = fill.saturating_sub(94).min(28);
    let fill_red = if clip { 12 } else { fill.saturating_sub(122).min(12) };
    unsafe {
        draw_h_bar(12, 178, 94, 5, fill_green, green, dim_pill);
        draw_h_bar(106, 178, 28, 5, fill_amber, amber, dim_pill);
        draw_h_bar(134, 178, 12, 5, fill_red, red, dim_pill);
        if draw_badge {
            if clip {
                lcd_draw_rect(152, 175, 36, 11, red);
                lcd_draw_bytes(158, 177, b"CLIP", white, red, 1);
            } else {
                lcd_draw_rect(152, 175, 36, 11, card_bg);
                lcd_draw_bytes(156, 177, b"LIVE", muted, card_bg, 1);
            }
        }
    }
}

#[derive(Clone, Copy)]
struct CachedUiState {
    slot: u16,
    preset_name: [u8; 13],
    active_mask: u16,
    empty_mask: u16,
    amp_mix_mask: u16,
    amp_mix_active: bool,
    order: [u8; 12],
    block_categories: [u8; 12],
    block_routes: [u8; 12],
    usb_configured: bool,
    cpu_pct: u8,
    dsp_warn: u8,
    tuner_enabled: bool,
    tuner_midi_note: u8,
    tuner_octave: i8,
    tuner_cents: i8,
    drum_enabled: bool,
    drum_bpm: u8,
    drum_style: u8,
    drum_subdivision: u8,
    drum_volume: u8,
    drum_sync: bool,
    drum_cursor: u8,
    bootloader_mode: bool,
    page: UiPage,
    selected_block: u8,
    selected_effect_id: u32,
    selected_model_label: [u8; 24],
    preview_vals: [i32; 3],
    block_params: [f32; opengp150_core::MAX_SLOT_PARAMS],
    param_cursor: u8,
    param_scroll: u8,
    param_editing: bool,
    global: opengp150_core::GlobalSettings,
    global_cursor: u8,
    global_eq_cursor: u8,
    exp_cursor: u8,
    exp_pct: u8,
    exp_raw: u16,
    exp2_pct: u8,
    exp2_raw: u16,
    exp_cal_step: u8,
    exp_cal_target: u8,
    exp_draft_dirty: bool,
    save_banner: bool,
    bt_active: bool,
    save_name: [u8; 16],
    save_cursor: u8,
    meter_level: u8,
    meter_clip: bool,
    preset_dirty: bool,
    gr_db_x10: u16,
    battery_pct: u8,
    battery_charging: bool,
    stomp_active_mask: u16,
    midi_learn_active: bool,
    clock_bpm: u16,
    stomp_cfg_hash: u16,
    ota_pct: Option<u8>,
    active_scene: u8,
    looper: opengp150_core::looper::LooperStatus,
    cpu_guard_banner: bool,
    stomp_help_open: bool,
    help_page: u8,
}

fn stomp_cfg_digest(cfg: &opengp150_core::midi::PresetMidiConfig) -> u16 {
    let mut raw = [0u8; opengp150_core::midi::PresetMidiConfig::WIRE_LEN];
    cfg.encode(&mut raw);
    opengp150_core::crc16_modbus(&raw)
}

static mut PREV_UI: Option<CachedUiState> = None;

fn extract_preset_name(src: &[u8]) -> [u8; 13] {
    let mut out = [b' '; 13];
    let n = src.len().min(13);
    for i in 0..n {
        let c = src[i];
        out[i] = if (0x20..=0x7E).contains(&c) { c } else { b' ' };
    }
    out
}

fn extract_preview_vals(
    effect_id: u32,
    cat: usize,
    params: &[f32; opengp150_core::MAX_SLOT_PARAMS],
) -> [i32; 3] {
    let descs = opengp150_core::effect_param_descs(effect_id, cat);
    let mut out = [0i32; 3];
    for k in 0..3.min(descs.len()) {
        let p_idx = descs[k].param_idx as usize;
        let val = if descs[k].unit == opengp150_core::ParamUnit::ModelIndex
            || p_idx >= opengp150_core::MAX_SLOT_PARAMS
        {
            opengp150_core::effect_model_from_id(effect_id, cat) as f32
        } else {
            params[p_idx]
        };
        out[k] = (val * 100.0) as i32;
    }
    out
}

#[inline]
fn read_desc_param_val(
    desc: &opengp150_core::BlockParamDesc,
    effect_id: u32,
    slot_or_cat: usize,
    params: &[f32; opengp150_core::MAX_SLOT_PARAMS],
) -> f32 {
    let p_idx = desc.param_idx as usize;
    if desc.unit == opengp150_core::ParamUnit::ModelIndex || p_idx >= opengp150_core::MAX_SLOT_PARAMS
    {
        opengp150_core::effect_model_from_id(effect_id, slot_or_cat) as f32
    } else {
        params[p_idx]
    }
}

fn format_param_right(
    desc: &opengp150_core::BlockParamDesc,
    val: f32,
    cat: usize,
    dst: &mut [u8],
) {
    dst.fill(b' ');
    let mut tmp = [0u8; 16];
    let n = opengp150_core::format_param_value(desc, val, cat, &mut tmp);
    let take = n.min(dst.len());
    let start = dst.len() - take;
    dst[start..].copy_from_slice(&tmp[..take]);
}

fn route_badge_3(route: u8) -> &'static [u8; 3] {
    match route {
        1 => b"L  ",
        2 => b"  R",
        _ => b"L+R",
    }
}

fn tuner_marker_x(cents: i8) -> u16 {
    let clamped = (cents as i32).clamp(-50, 50);
    (100 + 98 + (clamped * 90) / 50 - 3) as u16
}

fn global_item_eq(idx: usize, a: &opengp150_core::GlobalSettings, b: &opengp150_core::GlobalSettings) -> bool {
    match idx {
        0 => a.input_level_db == b.input_level_db,
        1 => a.output_vol == b.output_vol,
        2 => a.no_cab_left == b.no_cab_left,
        3 => a.no_cab_right == b.no_cab_right,
        4 => a.usb_mode == b.usb_mode,
        5 => a.usb_audio_vol == b.usb_audio_vol,
        6 => a.usb_rec_vol == b.usb_rec_vol,
        7 => true,
        8 => a.bt_vol == b.bt_vol,
        9 => a.midi_channel == b.midi_channel,
        10 => a.midi_in_source == b.midi_in_source,
        11 => {
            a.eq_enabled == b.eq_enabled
                && a.eq_post == b.eq_post
                && a.eq_low_cut_hz == b.eq_low_cut_hz
                && a.eq_high_cut_hz == b.eq_high_cut_hz
                && a.eq_band_types == b.eq_band_types
                && a.eq_bands == b.eq_bands
        }
        12 => true,
        13 => a.hp_mode == b.hp_mode,
        14 => a.usb_charge == b.usb_charge,
        15 => a.cpu_mode == b.cpu_mode,
        16 => a.lcd_brightness == b.lcd_brightness,
        17 => a.footswitch_mode == b.footswitch_mode,
        18 => a.midi_tx_feedback == b.midi_tx_feedback,
        19 => a.midi_clock_sync == b.midi_clock_sync,
        20 => a.auto_save_preset == b.auto_save_preset,
        21 => a.fine_param_step == b.fine_param_step,
        _ => true,
    }
}

fn global_eq_item_eq(idx: usize, a: &opengp150_core::GlobalSettings, b: &opengp150_core::GlobalSettings) -> bool {
    match idx {
        0 => a.eq_enabled == b.eq_enabled,
        1 => a.eq_post == b.eq_post,
        2 => a.eq_low_cut_hz == b.eq_low_cut_hz,
        3 => a.eq_high_cut_hz == b.eq_high_cut_hz,
        4 => (a.eq_band_types & 1) == (b.eq_band_types & 1),
        5 => a.eq_bands[0].freq_hz == b.eq_bands[0].freq_hz,
        6 => a.eq_bands[0].gain_db10 == b.eq_bands[0].gain_db10,
        7 => a.eq_bands[0].q_x10 == b.eq_bands[0].q_x10,
        8 => a.eq_bands[1].freq_hz == b.eq_bands[1].freq_hz,
        9 => a.eq_bands[1].gain_db10 == b.eq_bands[1].gain_db10,
        10 => a.eq_bands[1].q_x10 == b.eq_bands[1].q_x10,
        11 => a.eq_bands[2].freq_hz == b.eq_bands[2].freq_hz,
        12 => a.eq_bands[2].gain_db10 == b.eq_bands[2].gain_db10,
        13 => a.eq_bands[2].q_x10 == b.eq_bands[2].q_x10,
        14 => (a.eq_band_types & 2) == (b.eq_band_types & 2),
        15 => a.eq_bands[3].freq_hz == b.eq_bands[3].freq_hz,
        16 => a.eq_bands[3].gain_db10 == b.eq_bands[3].gain_db10,
        17 => a.eq_bands[3].q_x10 == b.eq_bands[3].q_x10,
        _ => true,
    }
}

fn fmt_freq_8(hz: u16) -> [u8; 8] {
    if hz == 0 {
        return *b"OFF     ";
    }
    let mut b = [b' '; 8];
    if hz >= 1000 {
        let tenths = (hz + 50) / 100;
        let whole = tenths / 10;
        let frac = tenths % 10;
        if whole >= 10 {
            b[0] = b'0' + ((whole / 10) as u8);
            b[1] = b'0' + ((whole % 10) as u8);
        } else {
            b[1] = b'0' + (whole as u8);
        }
        b[2] = b'.';
        b[3] = b'0' + (frac as u8);
        b[4] = b'k';
    } else {
        format_i32_right(hz as i32, &mut b[..5]);
        b[5] = b'H';
        b[6] = b'z';
    }
    b
}

fn fmt_tenth_8(v_tenths: i32, signed: bool, suffix: &[u8]) -> [u8; 8] {
    let mut b = [b' '; 8];
    let neg = v_tenths < 0;
    let abs = v_tenths.unsigned_abs();
    let whole = abs / 10;
    let frac = abs % 10;
    let mut p = 0usize;
    if neg {
        b[p] = b'-';
        p += 1;
    } else if signed && v_tenths > 0 {
        b[p] = b'+';
        p += 1;
    }
    if whole >= 10 {
        b[p] = b'0' + ((whole / 10).min(9) as u8);
        p += 1;
    }
    b[p] = b'0' + ((whole % 10) as u8);
    b[p + 1] = b'.';
    b[p + 2] = b'0' + (frac as u8);
    p += 3;
    for &ch in suffix {
        if p < 8 {
            b[p] = ch;
            p += 1;
        }
    }
    b
}

fn exp_item_eq(idx: usize, a: &opengp150_core::GlobalSettings, b: &opengp150_core::GlobalSettings) -> bool {
    match idx {
        0 => a.exp_source == b.exp_source,
        1 => a.ext_jack_mode == b.ext_jack_mode,
        2 => a.exp_target == b.exp_target,
        3 => a.exp_cal_min == b.exp_cal_min,
        4 => a.exp_cal_max == b.exp_cal_max,
        6 => a.exp2_target == b.exp2_target,
        7 => a.exp2_cal_min == b.exp2_cal_min,
        8 => a.exp2_cal_max == b.exp2_cal_max,
        10 => a.exp_curve == b.exp_curve,
        11 => a.exp_invert == b.exp_invert,
        12 => a.exp_auto_engage == b.exp_auto_engage,
        13 => a.exp2_auto_engage == b.exp2_auto_engage,
        _ => true,
    }
}

fn is_discrete_param_unit(unit: opengp150_core::ParamUnit) -> bool {
    use opengp150_core::ParamUnit;
    !matches!(
        unit,
        ParamUnit::Percent
            | ParamUnit::Ms
            | ParamUnit::Hz
            | ParamUnit::Db
            | ParamUnit::Dbu
            | ParamUnit::Ratio
            | ParamUnit::Degrees
            | ParamUnit::Q
            | ParamUnit::Decimal1
            | ParamUnit::Plain
    )
}

unsafe fn draw_mini_peq5_curve(
    x: u16,
    y: u16,
    w: u16,
    h: u16,
    enabled: bool,
    params: &[f32; opengp150_core::MAX_SLOT_PARAMS],
    bg: u16,
    border: u16,
    curve_col: u16,
    muted: u16,
) {
    unsafe {
        lcd_draw_rect(x, y, w, h, bg);
        draw_box_outline(x, y, w, h, 1, border);
        let mid_y = y + h / 2;
        lcd_draw_rect(x + 2, mid_y, w - 4, 1, border);
        let col = if enabled { curve_col } else { muted };
        let inner_w = (w - 4) as usize;
        let half_h = ((h as i32) / 2 - 2).max(1) as f32;
        let denom = inner_w.saturating_sub(1).max(1) as f32;
        for i in 0..inner_w {
            let t = (i as f32) / denom;
            let ex = t * 9.965_784; // log2(20000 / 20)
            let ei = ex as u32;
            let ef = ex - (ei as f32);
            let ep = 1.0 + ef * (0.693_147 + ef * (0.240_227 + ef * 0.055_504));
            let freq = 20.0 * f32::from_bits((ei + 127) << 23) * ep;
            let db = opengp150_core::dsp::peq5_response_db(params, freq, 48_000.0)
                .clamp(-15.0, 15.0);
            let dy = ((db / 15.0) * half_h) as i32;
            let py = ((mid_y as i32) - dy).clamp((y + 1) as i32, (y + h - 3) as i32) as u16;
            lcd_draw_rect(x + 2 + i as u16, py, 1, 2, col);
        }
    }
}

unsafe fn draw_mini_global_eq_curve(
    x: u16,
    y: u16,
    w: u16,
    h: u16,
    g: &opengp150_core::GlobalSettings,
    bg: u16,
    border: u16,
    curve_col: u16,
    muted: u16,
) {
    unsafe {
        lcd_draw_rect(x, y, w, h, bg);
        draw_box_outline(x, y, w, h, 1, border);
        let mid_y = y + h / 2;
        lcd_draw_rect(x + 2, mid_y, w - 4, 1, border);
        let col = if g.eq_enabled { curve_col } else { muted };
        let inner_w = (w - 4) as usize;
        let half_h = ((h as i32) / 2 - 2).max(1) as f32;
        let denom = inner_w.saturating_sub(1).max(1) as f32;
        for i in 0..inner_w {
            let t = (i as f32) / denom;
            let ex = t * 9.965_784; // log2(20000 / 20)
            let ei = ex as u32;
            let ef = ex - (ei as f32);
            let ep = 1.0 + ef * (0.693_147 + ef * (0.240_227 + ef * 0.055_504));
            let freq = 20.0 * f32::from_bits((ei + 127) << 23) * ep;
            let db = opengp150_core::dsp::eval_global_eq_mag_db(g, freq, 48_000.0).clamp(-12.0, 12.0);
            let dy = ((db / 12.0) * half_h) as i32;
            let py = ((mid_y as i32) - dy).clamp((y + 1) as i32, (y + h - 3) as i32) as u16;
            lcd_draw_rect(x + 2 + i as u16, py, 1, 2, col);
        }
    }
}

unsafe fn draw_mini_exp_curve(
    x: u16,
    y: u16,
    w: u16,
    h: u16,
    g: &opengp150_core::GlobalSettings,
    live_pct: u8,
    auto_thr: u8,
    bg: u16,
    border: u16,
    curve_col: u16,
    dot_col: u16,
    thr_col: u16,
) {
    unsafe {
        lcd_draw_rect(x, y, w, h, bg);
        draw_box_outline(x, y, w, h, 1, border);
        let inner_w = (w - 4) as usize;
        let inner_h = (h - 4) as usize;
        if auto_thr > 0 {
            let tx = x + 2 + (((auto_thr.min(100) as usize) * inner_w) / 100) as u16;
            lcd_draw_rect(tx.min(x + w - 2), y + 2, 1, h - 4, thr_col);
        }
        for i in 0..inner_w {
            let xn = (i as f32) / (inner_w.saturating_sub(1).max(1) as f32);
            let yn = opengp150_core::apply_exp_curve(xn, g.exp_curve, g.exp_invert);
            let px = x + 2 + i as u16;
            let py = y + h - 3 - ((yn * (inner_h.saturating_sub(1) as f32)) as u16);
            lcd_draw_rect(px, py, 1, 1, curve_col);
        }
        let lx = (live_pct.min(100) as f32) * 0.01;
        let ly = opengp150_core::apply_exp_curve(lx, g.exp_curve, g.exp_invert);
        let dx = x + 1 + ((lx * (inner_w.saturating_sub(1) as f32)) as u16);
        let dy = y + h - 4 - ((ly * (inner_h.saturating_sub(1) as f32)) as u16);
        lcd_draw_rect(dx.min(x + w - 4), dy.max(y + 1), 3, 3, dot_col);
    }
}

#[inline]
fn int_sqrt_u32(v: u32) -> u32 {
    if v <= 1 {
        return v;
    }
    let mut x = v;
    let mut y = (x + 1) >> 1;
    while y < x {
        x = y;
        y = (x + v / x) >> 1;
    }
    x
}

unsafe fn draw_circle_ring(cx: i32, cy: i32, r: i32, col: u16) {
    let r2 = r * r;
    let diag = (r * 72 + 50) / 100;
    for d in 0..=diag {
        let rem = (r2 - d * d).max(0) as u32;
        let q = int_sqrt_u32(rem) as i32;
        for &(px, py) in &[
            (cx + d, cy + q),
            (cx - d, cy + q),
            (cx + d, cy - q),
            (cx - d, cy - q),
            (cx + q, cy + d),
            (cx - q, cy + d),
            (cx + q, cy - d),
            (cx - q, cy - d),
        ] {
            unsafe { lcd_draw_rect(px.max(0) as u16, py.max(0) as u16, 1, 1, col) };
        }
    }
}

unsafe fn draw_mini_dual_mic_cab_cone(
    params: &[f32; opengp150_core::MAX_SLOT_PARAMS],
    card_bg: u16,
    border: u16,
    muted: u16,
    white: u16,
    cyan: u16,
    amber: u16,
    dim_col: u16,
) {
    use opengp150_core::cab_sim::{CabMicModel, WhiteboxCabId};
    unsafe {
        lcd_draw_rect(8, 66, 304, 60, card_bg);
        draw_box_outline(8, 66, 304, 60, 1, border);

        let cx = 42i32;
        let cy = 96i32;
        // Crosshair + concentric speaker cone + dust cap
        lcd_draw_rect((cx - 24) as u16, cy as u16, 49, 1, border);
        lcd_draw_rect(cx as u16, (cy - 24) as u16, 1, 49, border);
        draw_circle_ring(cx, cy, 24, muted);
        draw_circle_ring(cx, cy, 16, border);
        draw_circle_ring(cx, cy, 7, dim_col);

        let vol_a = if params[4].is_finite() { (params[4].clamp(0.0, 100.0) + 0.5) as i32 } else { 80 };
        let vol_b = if params[5].is_finite() { (params[5].clamp(0.0, 100.0) + 0.5) as i32 } else { 50 };
        let cab = WhiteboxCabId::from_u8(if params[6].is_finite() { (params[6].max(0.0) + 0.5) as u8 } else { 0 });
        let mic_a = CabMicModel::from_u8(if params[7].is_finite() { (params[7].max(0.0) + 0.5) as u8 } else { 0 });
        let pos_a = if params[8].is_finite() { params[8].clamp(0.0, 100.0) } else { 25.0 };
        let dst_a = if params[9].is_finite() { params[9].clamp(0.0, 100.0) } else { 20.0 };
        let mic_b = CabMicModel::from_u8(if params[10].is_finite() { (params[10].max(0.0) + 0.5) as u8 } else { 1 });
        let pos_b = if params[11].is_finite() { params[11].clamp(0.0, 100.0) } else { 55.0 };
        let dst_b = if params[12].is_finite() { params[12].clamp(0.0, 100.0) } else { 30.0 };
        let flags = if params[13].is_finite() { (params[13].clamp(0.0, 7.0) + 0.5) as u8 } else { 0 };
        let off_a = (flags & 1) != 0;
        let off_b = (flags & 2) != 0;
        let ph_b = (flags & 4) != 0;
        let room_mix = if params[14].is_finite() { (params[14].clamp(0.0, 100.0) + 0.5) as i32 } else { 15 };

        let col_a = if vol_a > 0 { cyan } else { dim_col };
        let col_b = if vol_b > 0 { amber } else { dim_col };
        let ax = (cx + ((pos_a * 0.21) as i32)).clamp(cx, cx + 22) as u16;
        let ay = (cy - (((dst_a - 35.0) * 0.16) as i32)).clamp(cy - 20, cy + 20) as u16;
        let bx = (cx - ((pos_b * 0.21) as i32)).clamp(cx - 22, cx) as u16;
        let by = (cy + (((dst_b - 35.0) * 0.16) as i32)).clamp(cy - 20, cy + 20) as u16;
        draw_box_outline(ax.saturating_sub(3), ay.saturating_sub(3), 7, 7, 1, col_a);
        lcd_draw_rect(ax.saturating_sub(1), ay.saturating_sub(1), 3, 3, if vol_a > 0 { white } else { dim_col });
        draw_box_outline(bx.saturating_sub(3), by.saturating_sub(3), 7, 7, 1, col_b);
        lcd_draw_rect(bx.saturating_sub(1), by.saturating_sub(1), 3, 3, if vol_b > 0 { white } else { dim_col });

        let mut line_a = *b"A:57  100% P: 25% D: 20%   ";
        let tag_a = mic_a.num_tag().as_bytes();
        line_a[2..2 + tag_a.len().min(3)].copy_from_slice(&tag_a[..tag_a.len().min(3)]);
        if tag_a.len() == 2 {
            line_a[4] = b' ';
        }
        format_i32_right(vol_a, &mut line_a[6..9]);
        format_i32_right((pos_a + 0.5) as i32, &mut line_a[13..16]);
        format_i32_right((dst_a + 0.5) as i32, &mut line_a[20..23]);
        if off_a {
            line_a[25..27].copy_from_slice(b"45");
        }
        lcd_draw_bytes(76, 73, &line_a, col_a, card_bg, 1);

        let mut line_b = *b"B:121  50% P: 55% D: 30%   ";
        let tag_b = mic_b.num_tag().as_bytes();
        line_b[2..2 + tag_b.len().min(3)].copy_from_slice(&tag_b[..tag_b.len().min(3)]);
        if tag_b.len() == 2 {
            line_b[4] = b' ';
        }
        format_i32_right(vol_b, &mut line_b[6..9]);
        format_i32_right((pos_b + 0.5) as i32, &mut line_b[13..16]);
        format_i32_right((dst_b + 0.5) as i32, &mut line_b[20..23]);
        if ph_b {
            line_b[25..27].copy_from_slice(b"PI");
        } else if off_b {
            line_b[25..27].copy_from_slice(b"45");
        }
        lcd_draw_bytes(76, 91, &line_b, col_b, card_bg, 1);

        let mut line_c = *b"Cab:                Rm:  0%";
        let cname = cab.label().as_bytes();
        let ctake = cname.len().min(15);
        line_c[4..4 + ctake].copy_from_slice(&cname[..ctake]);
        format_i32_right(room_mix, &mut line_c[23..26]);
        lcd_draw_bytes(76, 109, &line_c, muted, card_bg, 1);
    }
}

fn fmt_auto_eng_8(v: u8) -> [u8; 8] {
    if v == 0 {
        *b"OFF     "
    } else {
        let mut b = [b' '; 8];
        format_i32_right(v.min(100) as i32, &mut b[..5]);
        b[5] = b'%';
        b
    }
}

fn fmt_pct_8(v: u8) -> [u8; 8] {
    let mut b = [b' '; 8];
    format_i32_right(v.clamp(10, 100) as i32, &mut b[..5]);
    b[5] = b'%';
    b
}

/// Draws the OpenGP150 Studio Grid UI on the 320x240 ST7789V LCD using
/// differential updates so changing values never clears/flickers the screen or stalls audio ISR.
pub unsafe fn lcd_render_status(state: &LcdUiState<'_>, full_clear: bool) {
    const BG: u16 = rgb565(8, 8, 10);            // #08080A Signal canvas obsidian
    const TOP_BG: u16 = rgb565(20, 21, 24);      // #141518 Matte header/chrome
    const CARD_BG: u16 = rgb565(28, 30, 34);     // #1C1E22 Card surface
    const ROW_SEL_BG: u16 = rgb565(38, 42, 50);
    const EDIT_BG: u16 = rgb565(56, 38, 16);
    const BORDER: u16 = rgb565(42, 45, 52);      // #2A2D34 Hairline
    const WIRE: u16 = rgb565(108, 112, 122);     // #6C707A Signal wire
    const EMPTY_COL: u16 = rgb565(74, 78, 88);   // #4A4E58 Empty outline
    const TILE_BG: u16 = rgb565(18, 20, 24);
    const TILE_BYP_BG: u16 = rgb565(12, 13, 16);
    const AMP_MIX_COL: u16 = rgb565(236, 64, 122); // #EC407A Dual parallel Amp Mix
    const WHITE: u16 = rgb565(242, 244, 248);
    const MUTED: u16 = rgb565(138, 144, 156);
    const CYAN: u16 = rgb565(41, 182, 246);      // #29B6F6 Modulation / Accent
    const BLUE: u16 = rgb565(41, 182, 246);
    const GREEN: u16 = rgb565(67, 209, 88);      // #43D158 Delay / OK
    const AMBER: u16 = rgb565(232, 197, 71);     // #E8C547 Comp / Preset / Warn
    const RED: u16 = rgb565(229, 57, 53);        // #E53935 Amp / Critical
    const DIM_PILL: u16 = rgb565(16, 18, 22);

    // Order MUST match categories 0..12 (`PRE..VOL`, `12=AMIX`) & Suite category palette.
    const BLOCK_NAMES: [&[u8; 3]; 13] = [
        b"PRE", b"WAH", b"DST", b"NAM", b"AMP", b"NR ", b"CAB", b"EQ ", b"MOD", b"DLY", b"RVB",
        b"VOL", b"MIX",
    ];
    const BLOCK_COLORS: [u16; 13] = [
        rgb565(232, 197, 71),  // PRE/Comp  #E8C547
        rgb565(232, 197, 71),  // WAH       #E8C547
        rgb565(245, 130, 32),  // DST/Drive #F58220
        rgb565(229, 57, 53),   // NAM       #E53935
        rgb565(229, 57, 53),   // AMP       #E53935
        rgb565(232, 197, 71),  // NR/Gate   #E8C547
        rgb565(216, 67, 57),   // CAB/IR    #D84339
        rgb565(38, 166, 154),  // EQ        #26A69A
        rgb565(41, 182, 246),  // MOD       #29B6F6
        rgb565(67, 209, 88),   // DLY       #43D158
        rgb565(255, 112, 67),  // RVB       #FF7043
        rgb565(156, 163, 175), // VOL       #9CA3AF
        AMP_MIX_COL,           // AMP MIX   #EC407A
    ];
    const NOTE_NAMES: [&[u8; 2]; 12] = [
        b"C ", b"C#", b"D ", b"D#", b"E ", b"F ", b"F#", b"G ", b"G#", b"A ", b"A#", b"B ",
    ];

    let sel = (state.selected_block as usize).min(11);
    let sel_cat = (state.block_categories[sel] as usize).min(12);
    let preset_name = extract_preset_name(state.preset_name);
    let preview_vals = extract_preview_vals(state.selected_effect_id, sel, state.block_params);
    let cur_snap = CachedUiState {
        slot: state.slot,
        preset_name,
        active_mask: state.active_mask,
        empty_mask: state.empty_mask,
        amp_mix_mask: state.amp_mix_mask,
        amp_mix_active: state.amp_mix_active,
        order: *state.order,
        block_categories: *state.block_categories,
        block_routes: *state.block_routes,
        usb_configured: state.usb_configured,
        cpu_pct: state.cpu_pct,
        dsp_warn: state.dsp_warn,
        tuner_enabled: state.tuner_enabled,
        tuner_midi_note: state.tuner_midi_note,
        tuner_octave: state.tuner_octave,
        tuner_cents: state.tuner_cents,
        drum_enabled: state.drum_enabled,
        drum_bpm: state.drum_bpm,
        drum_style: state.drum_style,
        drum_subdivision: state.drum_subdivision,
        drum_volume: state.drum_volume,
        drum_sync: state.drum_sync,
        drum_cursor: state.drum_cursor,
        bootloader_mode: state.bootloader_mode,
        page: state.page,
        selected_block: sel as u8,
        selected_effect_id: state.selected_effect_id,
        selected_model_label: *state.selected_model_label,
        preview_vals,
        block_params: *state.block_params,
        param_cursor: state.param_cursor,
        param_scroll: state.param_scroll,
        param_editing: state.param_editing,
        global: *state.global,
        global_cursor: state.global_cursor,
        global_eq_cursor: state.global_eq_cursor,
        exp_cursor: state.exp_cursor,
        exp_pct: state.exp_pct,
        exp_raw: state.exp_raw,
        exp2_pct: state.exp2_pct,
        exp2_raw: state.exp2_raw,
        exp_cal_step: state.exp_cal_step,
        exp_cal_target: state.exp_cal_target,
        exp_draft_dirty: state.exp_draft_dirty,
        save_banner: state.save_banner,
        bt_active: state.bt_active,
        save_name: *state.save_name,
        save_cursor: state.save_cursor,
        meter_level: state.meter_level.min(100),
        meter_clip: state.meter_clip,
        preset_dirty: state.preset_dirty,
        gr_db_x10: state.gr_db_x10.min(300),
        battery_pct: state.battery_pct,
        battery_charging: state.battery_charging,
        stomp_active_mask: state.stomp_active_mask,
        midi_learn_active: state.midi_learn_active,
        clock_bpm: state.clock_bpm,
        stomp_cfg_hash: stomp_cfg_digest(state.midi_cfg),
        ota_pct: state.ota_pct,
        active_scene: state.active_scene,
        looper: state.looper,
        cpu_guard_banner: state.cpu_guard_banner,
        stomp_help_open: state.stomp_help_open,
        help_page: state.help_page,
    };

    unsafe {
        let prev_opt = PREV_UI;
        let page_changed = prev_opt.map(|p| p.page != state.page).unwrap_or(true);
        let cal_mode_changed = prev_opt
            .map(|p| {
                state.page == UiPage::ExpMenu && ((p.exp_cal_step == 0) != (state.exp_cal_step == 0))
            })
            .unwrap_or(false);
        let ota_mode_changed = prev_opt
            .map(|p| p.ota_pct.is_some() != state.ota_pct.is_some())
            .unwrap_or(false);
        let redraw_all = full_clear
            || prev_opt.is_none()
            || page_changed
            || cal_mode_changed
            || ota_mode_changed
            || prev_opt.map(|p| p.bootloader_mode != state.bootloader_mode).unwrap_or(false);

        let prev = prev_opt.unwrap_or(cur_snap);

        if redraw_all {
            if full_clear
                || prev_opt.is_none()
                || page_changed
                || ota_mode_changed
                || prev.bootloader_mode != state.bootloader_mode
            {
                lcd_draw_rect(0, 0, LCD_WIDTH, LCD_HEIGHT, BG);
                lcd_draw_rect(0, 0, LCD_WIDTH, 26, TOP_BG);
                lcd_draw_rect(0, 26, LCD_WIDTH, 1, BORDER);
            } else if cal_mode_changed {
                lcd_draw_rect(0, 62, LCD_WIDTH, LCD_HEIGHT - 62, BG);
            }
        }

        // Top bar (0..26) - non-overlapping HX/QC layout:
        // Left (6..180): P001 + Preset Name on Home, or page title on subpages.
        // Right (184..314): BT | USB | CPU mini bar | Battery icon + %
        if redraw_all
            || state.save_banner != prev.save_banner
            || state.cpu_guard_banner != prev.cpu_guard_banner
            || state.preset_dirty != prev.preset_dirty
            || page_changed
            || (state.page == UiPage::Home && (state.slot != prev.slot || preset_name != prev.preset_name))
        {
            lcd_draw_rect(4, 4, 178, 18, TOP_BG);
            if state.save_banner {
                lcd_draw_bytes(6, 6, b"SAVED FLASH!", GREEN, TOP_BG, 2);
            } else if state.cpu_guard_banner {
                lcd_draw_bytes(6, 6, b"EXT->TRB GRD", AMBER, TOP_BG, 2);
            } else if state.page == UiPage::Home {
                let mut slot_buf = [b'P', b'0', b'0', b'1', b' '];
                format_u16_pad(
                    opengp150_core::normalize_preset_slot(state.slot),
                    &mut slot_buf[1..4],
                    3,
                );
                if state.preset_dirty {
                    slot_buf[4] = b'*';
                }
                lcd_draw_bytes(6, 6, &slot_buf, AMBER, TOP_BG, 2);
                lcd_draw_bytes(68, 6, &preset_name[..9], WHITE, TOP_BG, 2);
            } else {
                let title: &[u8] = match state.page {
                    UiPage::Home => b"OPENGP150   ",
                    UiPage::BlockParams => {
                        if state.preset_dirty {
                            b"BLOCK EDIT* "
                        } else {
                            b"BLOCK PARAMS"
                        }
                    }
                    UiPage::EditChain => {
                        if state.preset_dirty {
                            b"CHAIN EDIT* "
                        } else {
                            b"CHAIN EDITOR"
                        }
                    }
                    UiPage::GlobalMenu => b"GLOBAL SETUP",
                    UiPage::GlobalEqMenu => b"GLOBAL EQ   ",
                    UiPage::ExpMenu => b"EXP PEDAL   ",
                    UiPage::StompGig => b"STOMP DECK  ",
                    UiPage::Looper => b"LOOPER 180s ",
                    UiPage::DrumMenu => b"DRUM / BPM  ",
                    UiPage::HelpGuide => b"HELP GUIDE  ",
                    UiPage::SavePrompt => b"SAVE PRESET ",
                };
                lcd_draw_bytes(6, 6, title, CYAN, TOP_BG, 2);
            }
        }

        if redraw_all || state.bt_active != prev.bt_active {
            let (bt_txt, bt_col) = if state.bt_active {
                (b"BT", BLUE)
            } else {
                (b"BT", EMPTY_COL)
            };
            lcd_draw_bytes(185, 9, bt_txt, bt_col, TOP_BG, 1);
        }
        if redraw_all || state.usb_configured != prev.usb_configured {
            let usb_fg = if state.usb_configured { GREEN } else { MUTED };
            lcd_draw_bytes(202, 9, b"USB", usb_fg, TOP_BG, 1);
        }
        // Compact CPU mini bar (x=226..254, y=8..17) — redraws on every 1px step or color threshold change.
        let cpu_px = |pct: u8| -> u16 { (((pct.min(100) as u16) * 24 + 50) / 100).clamp(1, 24) };
        let cpu_bar_col = |warn: u8, pct: u8| -> u16 {
            if warn >= 2 || pct >= 88 {
                RED
            } else if warn == 1 || pct >= 70 {
                AMBER
            } else {
                GREEN
            }
        };
        let fill_w = cpu_px(state.cpu_pct);
        let prev_fill_w = cpu_px(prev.cpu_pct);
        let bar_col = cpu_bar_col(state.dsp_warn, state.cpu_pct);
        let prev_bar_col = cpu_bar_col(prev.dsp_warn, prev.cpu_pct);
        if redraw_all
            || fill_w != prev_fill_w
            || bar_col != prev_bar_col
            || state.dsp_warn != prev.dsp_warn
        {
            let border_col = if state.dsp_warn >= 2 { RED } else { BORDER };
            draw_box_outline(226, 8, 28, 9, 1, border_col);
            draw_h_bar(228, 10, 24, 5, fill_w, bar_col, BG);
        }

        let bat_style = |pct_val: u8, chg: bool| -> (bool, u8, u16) {
            let valid = pct_val <= 100;
            let p = if valid { pct_val } else { 0 };
            let col = if chg {
                CYAN
            } else if !valid {
                MUTED
            } else if p <= 20 {
                RED
            } else if p <= 50 {
                AMBER
            } else {
                GREEN
            };
            (valid, p, col)
        };
        let (pct_valid, pct, bat_col) = bat_style(state.battery_pct, state.battery_charging);
        let (_, _, prev_bat_col) = bat_style(prev.battery_pct, prev.battery_charging);
        if redraw_all
            || state.battery_pct != prev.battery_pct
            || state.battery_charging != prev.battery_charging
        {
            if redraw_all || bat_col != prev_bat_col {
                draw_box_outline(260, 8, 13, 9, 1, bat_col);
                lcd_draw_rect(273, 10, 2, 5, bat_col);
            }
            let fill_w = if pct_valid {
                (((pct as u16) * 9 + 50) / 100).clamp(1, 9)
            } else {
                0
            };
            draw_h_bar(262, 10, 9, 5, fill_w, bat_col, TOP_BG);
            let mut text = *b"     ";
            if pct_valid {
                let mut nbuf = [b' '; 3];
                format_i32_right(pct as i32, &mut nbuf);
                let mut pos = 0usize;
                for &ch in &nbuf {
                    if ch != b' ' {
                        text[pos] = ch;
                        pos += 1;
                    }
                }
                text[pos] = b'%';
                pos += 1;
                if state.battery_charging && pos < text.len() {
                    text[pos] = b'+';
                }
            } else {
                text[..3].copy_from_slice(b"--%");
            }
            lcd_draw_bytes(278, 9, &text, bat_col, TOP_BG, 1);
        }

        if state.bootloader_mode {
            if redraw_all {
                lcd_draw_rect(0, 27, LCD_WIDTH, LCD_HEIGHT - 27, BG);
                lcd_draw_rect(8, 84, 304, 72, CARD_BG);
                lcd_draw_bytes(28, 112, b"BOOTLOADER / DFU...", AMBER, CARD_BG, 2);
            }
            PREV_UI = Some(cur_snap);
            return;
        }

        if let Some(ota_pct_raw) = state.ota_pct {
            let pct = ota_pct_raw.min(100);
            if redraw_all {
                lcd_draw_rect(0, 27, LCD_WIDTH, LCD_HEIGHT - 27, BG);
                lcd_draw_rect(8, 68, 304, 104, CARD_BG);
                draw_box_outline(8, 68, 304, 104, 1, CYAN);
            }
            if redraw_all || prev.ota_pct != Some(ota_pct_raw) {
                lcd_draw_rect(14, 86, 292, 24, CARD_BG);
                if pct >= 100 {
                    lcd_draw_bytes(24, 90, b"VERIFIED! REBOOTING...", GREEN, CARD_BG, 2);
                } else {
                    let mut title = *b"OTA UPDATE   0%     ";
                    let mut nbuf = [b' '; 3];
                    format_i32_right(pct as i32, &mut nbuf);
                    title[11..14].copy_from_slice(&nbuf);
                    lcd_draw_bytes(36, 90, &title[..15], AMBER, CARD_BG, 2);
                }
                draw_box_outline(24, 128, 272, 18, 1, BORDER);
                let fill_w = ((pct as u16) * 268) / 100;
                draw_h_bar(
                    26,
                    130,
                    268,
                    14,
                    fill_w,
                    if pct >= 100 { GREEN } else { CYAN },
                    BG,
                );
            }
            PREV_UI = Some(cur_snap);
            return;
        }

        match state.page {
            UiPage::Home => {
                // Signal chain canvas wires (drawn once + restored cleanly around selection)
                if redraw_all {
                    // IN terminal + row 0 trunk
                    lcd_draw_rect(4, 48, 6, 8, CYAN);
                    lcd_draw_rect(10, 51, 6, 2, WIRE);
                    // Right-turn serpentine wire -> mid line -> left-turn -> row 1 -> OUT terminal
                    lcd_draw_rect(305, 51, 9, 2, WIRE);
                    lcd_draw_rect(312, 51, 2, 30, WIRE);
                    lcd_draw_rect(6, 79, 308, 2, WIRE);
                    lcd_draw_rect(6, 79, 2, 30, WIRE);
                    lcd_draw_rect(6, 107, 10, 2, WIRE);
                    lcd_draw_rect(305, 107, 7, 2, WIRE);
                    lcd_draw_rect(310, 104, 6, 8, GREEN);
                }

                // Dual parallel `A/B DUAL` indicator on the mid serpentine wire when Amp Mix is active
                if redraw_all || state.amp_mix_active != prev.amp_mix_active {
                    if state.amp_mix_active {
                        lcd_draw_rect(120, 74, 80, 12, TILE_BG);
                        draw_box_outline(120, 74, 80, 12, 1, AMP_MIX_COL);
                        lcd_draw_bytes(130, 77, b"AMP MIX A/B", AMP_MIX_COL, TILE_BG, 1);
                    } else {
                        lcd_draw_rect(120, 74, 80, 12, BG);
                        lcd_draw_rect(120, 79, 80, 2, WIRE);
                    }
                }

                // 12 chain icon tiles in 2x6 serpentine order (`bx = 16 + col*49`, row0 `y=34`, row1 `y=90`, tile `44x38`)
                let prev_sel = (prev.selected_block as usize).min(11);
                for pos in 0..12usize {
                    let col = (pos % 6) as u16;
                    let row = (pos / 6) as u16;
                    let bx = 16 + col * 49;
                    let by = 34 + row * 56;

                    let slot = (state.order[pos] as usize).min(11);
                    let cat = (state.block_categories[slot] as usize).min(12);
                    let route = state.block_routes[slot].min(2);
                    let is_empty = ((state.empty_mask >> slot) & 1) != 0;
                    let is_mix = !is_empty && ((state.amp_mix_mask >> slot) & 1) != 0;
                    let on = !is_empty && ((state.active_mask >> slot) & 1) != 0;
                    let is_sel = slot == sel;

                    let p_slot = (prev.order[pos] as usize).min(11);
                    let p_cat = (prev.block_categories[p_slot] as usize).min(12);
                    let p_route = prev.block_routes[p_slot].min(2);
                    let was_empty = ((prev.empty_mask >> p_slot) & 1) != 0;
                    let was_mix = !was_empty && ((prev.amp_mix_mask >> p_slot) & 1) != 0;
                    let was_on = !was_empty && ((prev.active_mask >> p_slot) & 1) != 0;
                    let was_sel = p_slot == prev_sel;

                    let tile_changed = redraw_all
                        || slot != p_slot
                        || cat != p_cat
                        || route != p_route
                        || on != was_on
                        || is_empty != was_empty
                        || is_mix != was_mix;
                    if tile_changed {
                        if is_empty {
                            lcd_draw_rect(bx, by, 44, 38, BG);
                            draw_box_outline(bx, by, 44, 38, 1, EMPTY_COL);
                            lcd_draw_icon_16x12(bx + 14, by + 10, &BLOCK_ICONS_16X12[13], EMPTY_COL, BG);
                            lcd_draw_bytes(bx + 13, by + 26, b"---", EMPTY_COL, BG, 1);
                        } else {
                            let base_col = if is_mix { AMP_MIX_COL } else { BLOCK_COLORS[cat] };
                            let col_fg = if on { base_col } else { dim_rgb565(base_col) };
                            let tbg = if on { TILE_BG } else { TILE_BYP_BG };
                            lcd_draw_rect(bx, by, 44, 38, tbg);
                            draw_box_outline(bx, by, 44, 38, 1, col_fg);
                            lcd_draw_rect(bx + 1, by + 1, 42, 3, col_fg);
                            let icon_idx = if is_mix { 12 } else { cat };
                            lcd_draw_icon_16x12(bx + 14, by + 7, &BLOCK_ICONS_16X12[icon_idx], col_fg, tbg);
                            let tag = if is_mix { b"MIX" } else { BLOCK_NAMES[cat] };
                            lcd_draw_bytes(
                                bx + 13,
                                by + 24,
                                tag,
                                if on { WHITE } else { MUTED },
                                tbg,
                                1,
                            );
                            if route == 1 {
                                lcd_draw_rect(bx + 2, by + 34, 18, 2, CYAN);
                            } else if route == 2 {
                                lcd_draw_rect(bx + 24, by + 34, 18, 2, AMBER);
                            }
                        }
                    }
                    if redraw_all || tile_changed || is_sel != was_sel {
                        draw_box_outline(
                            bx - 2,
                            by - 2,
                            48,
                            42,
                            2,
                            if is_sel { WHITE } else { BG },
                        );
                        // Keep adjacent 2px signal wire flush against either the tile or white selection frame
                        let l_start = bx.saturating_sub(if col == 0 { 6 } else { 5 });
                        let l_end = if is_sel { bx - 2 } else { bx };
                        if l_end > l_start {
                            lcd_draw_rect(l_start, by + 17, l_end - l_start, 2, WIRE);
                        }
                        if col == 5 {
                            let r_start = if is_sel { bx + 46 } else { bx + 44 };
                            let r_end = bx + 49;
                            if r_end > r_start {
                                lcd_draw_rect(r_start, by + 17, r_end - r_start, 2, WIRE);
                            }
                        }
                    }
                }

                // Focused block model subtitle banner (y = 136..164)
                let sel_empty = ((state.empty_mask >> sel) & 1) != 0;
                let prev_sel_empty = ((prev.empty_mask >> prev_sel) & 1) != 0;
                let sel_on = !sel_empty && ((state.active_mask >> sel) & 1) != 0;
                let prev_sel_on = !prev_sel_empty && ((prev.active_mask >> prev_sel) & 1) != 0;
                let sel_route = state.block_routes[sel].min(2);
                let prev_sel_cat = (prev.block_categories[prev_sel] as usize).min(12);
                let prev_sel_route = prev.block_routes[prev_sel].min(2);
                let sel_is_mix = !sel_empty && ((state.amp_mix_mask >> sel) & 1) != 0;
                let sel_accent = if sel_empty {
                    EMPTY_COL
                } else if sel_is_mix {
                    AMP_MIX_COL
                } else {
                    BLOCK_COLORS[sel_cat]
                };

                if redraw_all
                    || sel != prev_sel
                    || sel_cat != prev_sel_cat
                    || sel_on != prev_sel_on
                    || sel_route != prev_sel_route
                    || sel_empty != prev_sel_empty
                    || state.selected_effect_id != prev.selected_effect_id
                    || *state.selected_model_label != prev.selected_model_label
                    || state.active_scene != prev.active_scene
                {
                    lcd_draw_rect(8, 136, 304, 27, CARD_BG);
                    draw_box_outline(8, 136, 304, 27, 1, BORDER);
                    lcd_draw_rect(8, 136, 4, 27, sel_accent);
                    if sel_empty {
                        lcd_draw_bytes(18, 143, b"Empty Slot    ", MUTED, CARD_BG, 2);
                        lcd_draw_bytes(246, 146, b"[EMPTY]", EMPTY_COL, CARD_BG, 1);
                    } else {
                        let lbl_str = opengp150_core::decode_cstr(state.selected_model_label).trim();
                        let fallback = opengp150_core::model_name(
                            sel_cat,
                            opengp150_core::effect_model_from_id(state.selected_effect_id, sel),
                        ).1;
                        let full_name = if !lbl_str.is_empty() { lbl_str } else { fallback };
                        let mut m_buf = [b' '; 14];
                        copy_label(&mut m_buf, full_name.as_bytes());
                        lcd_draw_bytes(18, 143, &m_buf, WHITE, CARD_BG, 2);
                        let mut st = *b"[ON ] L+R";
                        if !sel_on {
                            st[1..4].copy_from_slice(b"BYP");
                        }
                        st[6..9].copy_from_slice(route_badge_3(sel_route));
                        lcd_draw_bytes(246, 146, &st, if sel_on { GREEN } else { AMBER }, CARD_BG, 1);
                    }
                    let scene_colors = [CYAN, AMBER, AMP_MIX_COL, GREEN];
                    let act = state.active_scene.min(3) as usize;
                    for si in 0..3usize {
                        let sc_idx = if si == 2 && act == 3 { 3 } else { si };
                        let is_act = sc_idx == act;
                        let sx = 188 + (si as u16) * 19;
                        let s_bg = if is_act { scene_colors[sc_idx] } else { TOP_BG };
                        let s_fg = if is_act { BG } else { MUTED };
                        let tag = [b'S', b'1' + (sc_idx as u8)];
                        lcd_draw_rect(sx, 143, 17, 13, s_bg);
                        lcd_draw_bytes(sx + 3, 146, &tag, s_fg, s_bg, 1);
                    }
                }

                // Bottom quick strip (y = 169..240)
                let tuner_toggled = !redraw_all && (state.tuner_enabled != prev.tuner_enabled);
                let panel_fresh = redraw_all || tuner_toggled;
                if panel_fresh {
                    lcd_draw_rect(0, 168, LCD_WIDTH, 1, BORDER);
                    lcd_draw_rect(0, 169, LCD_WIDTH, 71, TOP_BG);
                }

                if state.tuner_enabled {
                    let has_note = state.tuner_midi_note < 12;
                    let prev_has_note = prev.tuner_midi_note < 12;
                    let in_tune = has_note && state.tuner_cents.abs() <= 5;
                    let was_in_tune = prev_has_note && prev.tuner_cents.abs() <= 5;
                    if panel_fresh
                        || state.tuner_midi_note != prev.tuner_midi_note
                        || state.tuner_octave != prev.tuner_octave
                        || in_tune != was_in_tune
                    {
                        let (note_str, note_col) = if has_note {
                            let note = NOTE_NAMES[state.tuner_midi_note as usize];
                            let oct = b'0' + (state.tuner_octave.clamp(0, 9) as u8);
                            ([note[0], note[1], oct], if in_tune { GREEN } else { CYAN })
                        } else {
                            (*b"-- ", MUTED)
                        };
                        lcd_draw_bytes(16, 188, &note_str, note_col, TOP_BG, 3);
                    }

                    const BAR_X: u16 = 100;
                    const BAR_W: u16 = 196;
                    const CENTER_X: u16 = BAR_X + BAR_W / 2 - 1;
                    let marker_x = tuner_marker_x(if has_note { state.tuner_cents } else { 0 });
                    let prev_mx = tuner_marker_x(if prev_has_note { prev.tuner_cents } else { 0 });
                    let m_col = if !has_note {
                        MUTED
                    } else if in_tune {
                        GREEN
                    } else {
                        AMBER
                    };
                    if panel_fresh {
                        lcd_draw_rect(BAR_X, 196, BAR_W, 12, DIM_PILL);
                        lcd_draw_rect(CENTER_X, 192, 3, 20, WHITE);
                        lcd_draw_rect(marker_x, 194, 7, 16, m_col);
                    } else if marker_x != prev_mx || in_tune != was_in_tune || has_note != prev_has_note {
                        lcd_draw_rect(prev_mx, 194, 7, 2, TOP_BG);
                        lcd_draw_rect(prev_mx, 196, 7, 12, DIM_PILL);
                        lcd_draw_rect(prev_mx, 208, 7, 2, TOP_BG);
                        if prev_mx < CENTER_X + 3 && prev_mx + 7 > CENTER_X {
                            lcd_draw_rect(CENTER_X, 192, 3, 20, WHITE);
                        }
                        lcd_draw_rect(marker_x, 194, 7, 16, m_col);
                    }
                    // Strobe tick ribbon above and below precision needle
                    if panel_fresh
                        || state.tuner_cents != prev.tuner_cents
                        || has_note != prev_has_note
                        || in_tune != was_in_tune
                    {
                        let strobe_shift = if has_note {
                            ((state.tuner_cents as i32 * 3) / 4).rem_euclid(14) as u16
                        } else {
                            0
                        };
                        let tick_col = if !has_note {
                            BORDER
                        } else if in_tune {
                            GREEN
                        } else {
                            CYAN
                        };
                        lcd_draw_rect(BAR_X, 184, BAR_W, 4, TOP_BG);
                        lcd_draw_rect(BAR_X, 215, BAR_W, 4, TOP_BG);
                        let mut sx = BAR_X + strobe_shift;
                        while sx + 6 <= BAR_X + BAR_W {
                            lcd_draw_rect(sx, 184, 6, 4, tick_col);
                            lcd_draw_rect(sx, 215, 6, 4, tick_col);
                            sx += 14;
                        }
                    }
                } else {
                    let meter_lvl = state.meter_level.min(100);
                    let prev_meter_lvl = prev.meter_level.min(100);
                    if panel_fresh || meter_lvl != prev_meter_lvl || state.meter_clip != prev.meter_clip {
                        draw_audio_meter_bar(
                            meter_lvl,
                            state.meter_clip,
                            panel_fresh || state.meter_clip != prev.meter_clip,
                            GREEN,
                            AMBER,
                            RED,
                            DIM_PILL,
                            TOP_BG,
                            WHITE,
                            MUTED,
                        );
                    }

                    if panel_fresh
                        || state.exp_pct != prev.exp_pct
                        || state.exp2_pct != prev.exp2_pct
                        || state.global.exp_source != prev.global.exp_source
                        || state.global.ext_jack_mode != prev.global.ext_jack_mode
                    {
                        let home_pct = if state.global.exp_source == 1 && state.global.ext_jack_mode != 0 {
                            state.exp2_pct
                        } else {
                            state.exp_pct
                        };
                        let mut exp_buf = *b"EXP:000%";
                        format_u16_pad(home_pct.min(100) as u16, &mut exp_buf[4..7], 3);
                        lcd_draw_bytes(198, 177, &exp_buf, CYAN, TOP_BG, 1);
                    }

                    let vol = state.global.output_vol.min(100);
                    if panel_fresh || vol != prev.global.output_vol.min(100) {
                        let mut vol_buf = *b"VOL:000%";
                        format_u16_pad(vol as u16, &mut vol_buf[4..7], 3);
                        lcd_draw_bytes(256, 177, &vol_buf, WHITE, TOP_BG, 1);
                    }

                    if panel_fresh
                        || sel != prev_sel
                        || state.selected_effect_id != prev.selected_effect_id
                        || sel_empty != prev_sel_empty
                        || preview_vals != prev.preview_vals
                    {
                        if sel_empty {
                            lcd_draw_bytes(12, 197, b"EMPTY SLOT - Hold EDIT to insert FX   ", MUTED, TOP_BG, 1);
                        } else {
                            let descs = opengp150_core::effect_param_descs(state.selected_effect_id, sel);
                            let mut p_line = [b' '; 48];
                            for k in 0..3.min(descs.len()) {
                                let base = k * 16;
                                let n = descs[k].name.as_bytes();
                                let len = n.len().min(6);
                                p_line[base..base + len].copy_from_slice(&n[..len]);
                                p_line[base + len] = b':';
                                let val = read_desc_param_val(
                                    &descs[k],
                                    state.selected_effect_id,
                                    sel,
                                    state.block_params,
                                );
                                format_param_right(
                                    &descs[k],
                                    val,
                                    sel_cat,
                                    &mut p_line[base + len + 1..base + 15],
                                );
                            }
                            lcd_draw_bytes(12, 197, &p_line, CYAN, TOP_BG, 1);
                        }
                    }

                    if panel_fresh {
                        lcd_draw_bytes(12, 219, b"PARA:Ed EDIT:On Hold:Chn", MUTED, TOP_BG, 1);
                        lcd_draw_bytes(
                            238,
                            219,
                            if state.sample_rate >= 46_000 { b"48k" } else { b"44k" },
                            MUTED,
                            TOP_BG,
                            1,
                        );
                        lcd_draw_bytes(266, 219, opengp150_core::FW_VERSION_BYTES, AMBER, TOP_BG, 1);
                    }
                    if panel_fresh
                        || state.drum_enabled != prev.drum_enabled
                        || state.drum_bpm != prev.drum_bpm
                    {
                        let mut dbuf = *b"DR:---";
                        if state.drum_enabled {
                            format_u16_pad(state.drum_bpm as u16, &mut dbuf[3..6], 3);
                        }
                        lcd_draw_bytes(
                            158,
                            219,
                            &dbuf,
                            if state.drum_enabled { GREEN } else { EMPTY_COL },
                            TOP_BG,
                            1,
                        );
                    }
                    if panel_fresh
                        || state.midi_learn_active != prev.midi_learn_active
                        || state.global.footswitch_mode != prev.global.footswitch_mode
                        || state.clock_bpm != prev.clock_bpm
                    {
                        let (badge, bfg, bbg) = if state.midi_learn_active {
                            (*b"LEARN!", BG, AMBER)
                        } else if state.global.footswitch_mode == 1 {
                            (*b"[STMP]", GREEN, TOP_BG)
                        } else if state.global.footswitch_mode == 2 {
                            (*b"[SCEN]", CYAN, TOP_BG)
                        } else if state.global.footswitch_mode == 3 {
                            (*b"[HYBR]", AMBER, TOP_BG)
                        } else if state.clock_bpm >= 40 {
                            let mut cb = *b"CK:000";
                            format_u16_pad(state.clock_bpm.min(999), &mut cb[3..6], 3);
                            (cb, CYAN, TOP_BG)
                        } else {
                            (*b"[PTCH]", MUTED, TOP_BG)
                        };
                        lcd_draw_bytes(198, 219, &badge, bfg, bbg, 1);
                    }
                }
            }
            UiPage::BlockParams => {
                let prev_sel = (prev.selected_block as usize).min(11);
                let prev_sel_cat = (prev.block_categories[prev_sel] as usize).min(12);
                let sel_empty = ((state.empty_mask >> sel) & 1) != 0;
                let prev_sel_empty = ((prev.empty_mask >> prev_sel) & 1) != 0;
                let sel_on = !sel_empty && ((state.active_mask >> sel) & 1) != 0;
                let prev_sel_on = !prev_sel_empty && ((prev.active_mask >> prev_sel) & 1) != 0;
                let sel_route = state.block_routes[sel].min(2);
                let prev_sel_route = prev.block_routes[prev_sel].min(2);
                let sel_is_mix = !sel_empty && ((state.amp_mix_mask >> sel) & 1) != 0;
                let block_col = if sel_empty {
                    EMPTY_COL
                } else if sel_is_mix {
                    AMP_MIX_COL
                } else {
                    BLOCK_COLORS[sel_cat]
                };

                let descs = opengp150_core::effect_param_descs(state.selected_effect_id, sel);
                let count = descs.len();
                let cursor = (state.param_cursor as usize).min(count.saturating_sub(1));
                let visible = 5usize;
                let max_scroll = count.saturating_sub(visible);
                let scroll = (state.param_scroll as usize).min(max_scroll);

                let prev_count = opengp150_core::effect_param_descs(prev.selected_effect_id, prev_sel).len();
                let prev_cursor = (prev.param_cursor as usize).min(prev_count.saturating_sub(1));
                let prev_scroll = (prev.param_scroll as usize).min(prev_count.saturating_sub(visible));

                if redraw_all {
                    lcd_draw_rect(8, 32, 304, 30, CARD_BG);
                    draw_box_outline(8, 32, 304, 30, 1, BORDER);
                }
                if redraw_all
                    || sel != prev_sel
                    || sel_cat != prev_sel_cat
                    || sel_empty != prev_sel_empty
                    || state.selected_effect_id != prev.selected_effect_id
                    || *state.selected_model_label != prev.selected_model_label
                {
                    lcd_draw_rect(8, 32, 4, 30, block_col);
                    let icon_idx = if sel_empty { 13 } else if sel_is_mix { 12 } else { sel_cat };
                    lcd_draw_icon_16x12(16, 41, &BLOCK_ICONS_16X12[icon_idx], block_col, CARD_BG);
                    if sel_empty {
                        lcd_draw_bytes(38, 40, b"Empty Slot    ", MUTED, CARD_BG, 2);
                    } else {
                        let lbl_str = opengp150_core::decode_cstr(state.selected_model_label).trim();
                        let fallback = opengp150_core::model_name(
                            sel_cat,
                            opengp150_core::effect_model_from_id(state.selected_effect_id, sel),
                        ).1;
                        let full_name = if !lbl_str.is_empty() { lbl_str } else { fallback };
                        let mut m_buf = [b' '; 14];
                        copy_label(&mut m_buf, full_name.as_bytes());
                        lcd_draw_bytes(38, 40, &m_buf, WHITE, CARD_BG, 2);
                    }
                }
                if redraw_all
                    || sel != prev_sel
                    || sel_on != prev_sel_on
                    || sel_route != prev_sel_route
                    || sel_empty != prev_sel_empty
                {
                    if sel_empty {
                        lcd_draw_bytes(212, 43, b"[EMPTY]     ", MUTED, CARD_BG, 1);
                    } else {
                        let mut st = *b"[ON ] L+R ";
                        if !sel_on {
                            st[1..4].copy_from_slice(b"BYP");
                        }
                        st[6..9].copy_from_slice(route_badge_3(sel_route));
                        lcd_draw_bytes(212, 43, &st, if sel_on { GREEN } else { AMBER }, CARD_BG, 1);
                    }
                }
                if redraw_all || cursor != prev_cursor || count != prev_count || state.param_editing != prev.param_editing {
                    let mut cbuf = *b"01/01";
                    if count == 0 {
                        cbuf.copy_from_slice(b"--/--");
                    } else {
                        format_u16_pad((cursor + 1) as u16, &mut cbuf[0..2], 2);
                        format_u16_pad(count as u16, &mut cbuf[3..5], 2);
                    }
                    lcd_draw_bytes(
                        276,
                        43,
                        &cbuf,
                        if state.param_editing { AMBER } else { MUTED },
                        CARD_BG,
                        1,
                    );
                }

                let effect_changed = !redraw_all
                    && (sel != prev_sel
                        || sel_cat != prev_sel_cat
                        || state.selected_effect_id != prev.selected_effect_id
                        || sel_empty != prev_sel_empty);
                if effect_changed {
                    lcd_draw_rect(8, 68, 304, 166, BG);
                }

                let eq_model_idx = opengp150_core::effect_model_from_id(state.selected_effect_id, sel);
                let eq_model = opengp150_core::EqModel::from_usize(eq_model_idx);
                let is_geq7 = sel_cat == opengp150_core::CAT_EQ
                    && matches!(
                        eq_model,
                        opengp150_core::EqModel::Gtr7Band | opengp150_core::EqModel::Bass7Band
                    );
                let is_dynamics = opengp150_core::is_dynamics_effect(state.selected_effect_id, sel);
                let cab_ir_val = state.block_params[opengp150_core::CAB_IR_SLOT_PARAM_IDX];
                let prev_cab_ir_val = prev.block_params[opengp150_core::CAB_IR_SLOT_PARAM_IDX];
                let cab_ir_toggled = sel_cat == 6
                    && ((cab_ir_val >= 0.5) != (prev_cab_ir_val >= 0.5));
                let is_dual_mic_cab = sel_cat == 6 && cab_ir_val < 0.5;
                let nam_pwr_val = state.block_params[opengp150_core::NAM_PWR_AMP_PARAM_IDX];
                let prev_nam_pwr_val = prev.block_params[opengp150_core::NAM_PWR_AMP_PARAM_IDX];
                let nam_pwr_toggled = sel_cat == 3
                    && ((nam_pwr_val >= 0.5) != (prev_nam_pwr_val >= 0.5));
                if sel_empty || count == 0 {
                    if redraw_all || effect_changed {
                        lcd_draw_bytes(100, 124, b"EMPTY SLOT", MUTED, BG, 2);
                        lcd_draw_bytes(88, 150, b"Hold EDIT to assign FX", MUTED, BG, 1);
                    }
                } else if is_geq7 {
                    // 7-band vertical graphic EQ sliders (`y = 66..126`) + 3 parameter rows (`y = 132..228`)
                    let geq_changed = redraw_all
                        || effect_changed
                        || cursor != prev_cursor
                        || state.param_editing != prev.param_editing
                        || (0..8).any(|i| {
                            state.block_params[i].to_bits() != prev.block_params[i].to_bits()
                        });
                    if geq_changed {
                        const GTR_BAND_TAGS: [&[u8; 3]; 7] = [b"100", b"200", b"400", b"800", b"1k6", b"3k2", b"6k4"];
                        const BASS_BAND_TAGS: [&[u8; 3]; 7] = [b" 50", b"120", b"400", b"500", b"800", b"4k5", b"10k"];
                        let tags = if eq_model == opengp150_core::EqModel::Bass7Band {
                            &BASS_BAND_TAGS
                        } else {
                            &GTR_BAND_TAGS
                        };
                        lcd_draw_rect(8, 66, 304, 60, CARD_BG);
                        draw_box_outline(8, 66, 304, 60, 1, BORDER);
                        lcd_draw_rect(14, 92, 260, 1, BORDER);
                        for b in 0..7usize {
                            let sx = 16 + (b as u16) * 37;
                            let g = state.block_params[b].clamp(-15.0, 15.0);
                            let is_sel = cursor == b;
                            lcd_draw_rect(sx + 13, 72, 4, 40, DIM_PILL);
                            let cap_y = ((90.0 - (g / 15.0) * 18.0) as i32).clamp(72, 108) as u16;
                            let cap_col = if is_sel && state.param_editing {
                                AMBER
                            } else if is_sel {
                                WHITE
                            } else {
                                CYAN
                            };
                            lcd_draw_rect(sx + 9, cap_y, 12, 4, cap_col);
                            lcd_draw_bytes(sx + 6, 115, tags[b], if is_sel { AMBER } else { MUTED }, CARD_BG, 1);
                        }
                        let lvl = state.block_params[7].clamp(-15.0, 15.0);
                        let lvl_y = ((90.0 - (lvl / 15.0) * 18.0) as i32).clamp(72, 108) as u16;
                        lcd_draw_rect(287, 72, 4, 40, DIM_PILL);
                        lcd_draw_rect(283, lvl_y, 12, 4, if cursor == 7 { WHITE } else { GREEN });
                        lcd_draw_bytes(279, 115, b"LVL", if cursor == 7 { AMBER } else { MUTED }, CARD_BG, 1);
                    }
                    let row_vis = 3usize;
                    let geq_scroll = cursor.saturating_sub(row_vis - 1).min(count.saturating_sub(row_vis));
                    for row in 0..row_vis {
                        let y = 132 + (row as u16) * 33;
                        let idx = geq_scroll + row;
                        if idx >= count {
                            lcd_draw_rect(8, y, 304, 30, BG);
                            continue;
                        }
                        let d = descs[idx];
                        let is_cur = idx == cursor;
                        let row_bg = if is_cur && state.param_editing {
                            EDIT_BG
                        } else if is_cur {
                            ROW_SEL_BG
                        } else {
                            CARD_BG
                        };
                        lcd_draw_rect(8, y, 304, 30, row_bg);
                        if is_cur {
                            draw_box_outline(8, y, 304, 30, 1, if state.param_editing { AMBER } else { WHITE });
                        }
                        let mut lbl = [b' '; 9];
                        copy_label(&mut lbl, d.name.as_bytes());
                        lcd_draw_bytes(18, y + 8, &lbl, WHITE, row_bg, 2);
                        let val = read_desc_param_val(
                            &d,
                            state.selected_effect_id,
                            sel,
                            state.block_params,
                        );
                        let mut vbuf = [b' '; 10];
                        format_param_right(&d, val, sel_cat, &mut vbuf);
                        lcd_draw_bytes(
                            184,
                            y + 8,
                            &vbuf,
                            if state.param_editing && is_cur { AMBER } else if is_cur { WHITE } else { CYAN },
                            row_bg,
                            2,
                        );
                    }
                } else {
                    let is_peq_block = sel_cat == opengp150_core::CAT_EQ
                        && eq_model == opengp150_core::EqModel::Para5Band;
                    if is_dynamics
                        && (redraw_all || effect_changed || cur_snap.gr_db_x10 != prev.gr_db_x10)
                    {
                        // Live Gain Reduction meter (active ONLY on dynamics Edit Screen)
                        lcd_draw_rect(8, 66, 304, 22, CARD_BG);
                        draw_box_outline(8, 66, 304, 22, 1, BORDER);
                        lcd_draw_bytes(14, 73, b"GR", AMBER, CARD_BG, 1);
                        // 184px right-to-left reduction bar (0..-30.0 dB)
                        let gr = cur_snap.gr_db_x10.min(300);
                        let fill = ((gr as u32 * 184) / 300) as u16;
                        let empty = 184u16.saturating_sub(fill);
                        if empty > 0 {
                            lcd_draw_rect(34, 72, empty, 10, DIM_PILL);
                        }
                        if fill > 0 {
                            let bar_col = if gr >= 180 { RED } else { AMBER };
                            lcd_draw_rect(34 + empty, 72, fill, 10, bar_col);
                        }
                        let mut gbuf = *b" -0.0dB";
                        let whole = gr / 10;
                        let tenths = gr % 10;
                        if whole >= 10 {
                            gbuf[0] = b'-';
                            gbuf[1] = b'0' + (whole / 10) as u8;
                            gbuf[2] = b'0' + (whole % 10) as u8;
                        } else {
                            gbuf[0] = b' ';
                            gbuf[1] = if gr > 0 { b'-' } else { b' ' };
                            gbuf[2] = b'0' + whole as u8;
                        }
                        gbuf[3] = b'.';
                        gbuf[4] = b'0' + tenths as u8;
                        lcd_draw_bytes(224, 73, &gbuf, if gr > 0 { AMBER } else { MUTED }, CARD_BG, 1);
                    } else if is_peq_block {
                        let peq_changed = redraw_all
                            || effect_changed
                            || sel_on != prev_sel_on
                            || cursor != prev_cursor
                            || (0..opengp150_core::MAX_SLOT_PARAMS).any(|i| {
                                state.block_params[i].to_bits() != prev.block_params[i].to_bits()
                            });
                        if peq_changed {
                            draw_mini_peq5_curve(
                                8,
                                66,
                                304,
                                60,
                                sel_on,
                                state.block_params,
                                CARD_BG,
                                BORDER,
                                block_col,
                                MUTED,
                            );
                            let active_band = match descs.get(cursor).map(|d| d.param_idx) {
                                Some(1..=3) => Some(0usize),
                                Some(4..=6) => Some(1usize),
                                Some(7..=9) => Some(2usize),
                                Some(10..=12) => Some(3usize),
                                Some(13..=15) => Some(4usize),
                                _ => None,
                            };
                            const BAND_COLS: [u16; 5] = [
                                rgb565(232, 197, 71),
                                rgb565(67, 209, 88),
                                rgb565(41, 182, 246),
                                rgb565(171, 71, 188),
                                rgb565(255, 112, 67),
                            ];
                            let mut dots: [(f32, f32); 5] = [
                                (100.0, 0.0),
                                (320.0, 0.0),
                                (1000.0, 0.0),
                                (3200.0, 0.0),
                                (8000.0, 0.0),
                            ];
                            for b_idx in 0..5 {
                                let fi = 1 + b_idx * 3;
                                let gi = 2 + b_idx * 3;
                                let fhz = state.block_params[fi];
                                let gdb = state.block_params[gi];
                                if fhz.is_finite() {
                                    dots[b_idx].0 = fhz;
                                }
                                if gdb.is_finite() {
                                    dots[b_idx].1 = gdb;
                                }
                            }
                            for (b_idx, &(fhz, gdb)) in dots.iter().enumerate() {
                                let ratio = (fhz.clamp(20.0, 20000.0) / 20.0).max(1.0);
                                let bits = ratio.to_bits();
                                let e = ((bits >> 23) as i32 - 127) as f32;
                                let m = f32::from_bits((bits & 0x007F_FFFF) | 0x3F80_0000) - 1.0;
                                let log2_r = e + m * (1.442_695 - 0.5 * m);
                                let t = (log2_r / 9.965_784).clamp(0.0, 1.0);
                                let bx: u16 = 10 + (t * 299.0) as u16;
                                let db = gdb.clamp(-15.0, 15.0);
                                let by: u16 = (96.0 - (db / 15.0) * 28.0).clamp(68.0, 122.0) as u16;
                                let is_act = active_band == Some(b_idx);
                                if is_act {
                                    lcd_draw_rect(
                                        bx.saturating_sub(3),
                                        by.saturating_sub(3),
                                        7,
                                        7,
                                        AMBER,
                                    );
                                    draw_box_outline(
                                        bx.saturating_sub(3),
                                        by.saturating_sub(3),
                                        7,
                                        7,
                                        1,
                                        WHITE,
                                    );
                                } else {
                                    lcd_draw_rect(
                                        bx.saturating_sub(1),
                                        by.saturating_sub(1),
                                        3,
                                        3,
                                        BAND_COLS[b_idx],
                                    );
                                }
                            }
                        }
                    } else if is_dual_mic_cab {
                        let cab_gfx_changed = redraw_all
                            || effect_changed
                            || cab_ir_toggled
                            || (4..=opengp150_core::CAB_MODE_PARAM_IDX).any(|i| {
                                state.block_params[i].to_bits() != prev.block_params[i].to_bits()
                            });
                        if cab_gfx_changed {
                            draw_mini_dual_mic_cab_cone(
                                state.block_params,
                                CARD_BG,
                                BORDER,
                                MUTED,
                                WHITE,
                                CYAN,
                                AMBER,
                                EMPTY_COL,
                            );
                        }
                    }

                    let use_3row = is_peq_block || is_dual_mic_cab;
                    let row_vis = if is_dynamics {
                        4usize
                    } else if use_3row {
                        3usize
                    } else {
                        visible
                    };
                    let row_y0 = if is_dynamics {
                        94u16
                    } else if use_3row {
                        132u16
                    } else {
                        68u16
                    };
                    let row_stride = if is_dynamics {
                        34u16
                    } else if use_3row {
                        33u16
                    } else {
                        33u16
                    };
                    let eff_scroll = if is_dynamics || use_3row {
                        cursor.saturating_sub(row_vis - 1).min(count.saturating_sub(row_vis))
                    } else {
                        scroll
                    };
                    let prev_eff_scroll = if is_dynamics || use_3row {
                        prev_cursor.saturating_sub(row_vis - 1).min(prev_count.saturating_sub(row_vis))
                    } else {
                        prev_scroll
                    };

                    for row in 0..row_vis {
                        let y = row_y0 + (row as u16) * row_stride;
                        let idx = eff_scroll + row;
                        let prev_idx = prev_eff_scroll + row;
                        if idx >= count {
                            if redraw_all || effect_changed || prev_idx < prev_count {
                                lcd_draw_rect(8, y, 304, 30, BG);
                            }
                            continue;
                        }
                        let d = descs[idx];
                        let is_disabled = opengp150_core::is_cab_param_disabled_for_ir(
                            sel_cat,
                            d.param_idx,
                            cab_ir_val,
                        ) || opengp150_core::is_nam_power_param_disabled(
                            sel_cat,
                            d.param_idx,
                            nam_pwr_val,
                        );
                        let is_cur = idx == cursor && !is_disabled;
                        let was_cur = !redraw_all && !effect_changed && idx == prev_cursor;
                        let row_bg = if is_disabled {
                            BG
                        } else if is_cur && state.param_editing {
                            EDIT_BG
                        } else if is_cur {
                            ROW_SEL_BG
                        } else {
                            CARD_BG
                        };

                        let row_bg_changed = redraw_all
                            || effect_changed
                            || cab_ir_toggled
                            || nam_pwr_toggled
                            || eff_scroll != prev_eff_scroll
                            || prev_idx >= prev_count
                            || (is_cur != was_cur)
                            || ((is_cur || was_cur) && state.param_editing != prev.param_editing);

                        if row_bg_changed {
                            lcd_draw_rect(8, y, 304, 30, row_bg);
                            if is_disabled {
                                draw_box_outline(8, y, 304, 30, 1, DIM_PILL);
                            } else if is_cur {
                                draw_box_outline(
                                    8,
                                    y,
                                    304,
                                    30,
                                    1,
                                    if state.param_editing { AMBER } else { WHITE },
                                );
                            }
                            if row < 3 && !is_disabled {
                                let ktag = [b'K', b'1' + (row as u8)];
                                lcd_draw_bytes(14, y + 11, &ktag, AMBER, row_bg, 1);
                            }
                            let mut lbl = [b' '; 9];
                            copy_label(&mut lbl, d.name.as_bytes());
                            lcd_draw_bytes(
                                36,
                                y + 8,
                                &lbl,
                                if is_disabled { MUTED } else { WHITE },
                                row_bg,
                                2,
                            );
                        }

                        let val = read_desc_param_val(
                            &d,
                            state.selected_effect_id,
                            sel,
                            state.block_params,
                        );
                        let prev_val = read_desc_param_val(
                            &d,
                            prev.selected_effect_id,
                            prev_sel,
                            &prev.block_params,
                        );
                        if row_bg_changed || val.to_bits() != prev_val.to_bits() {
                            if is_disabled {
                                lcd_draw_bytes(176, y + 8, b"N/A (IR)", MUTED, row_bg, 2);
                            } else if is_discrete_param_unit(d.unit) {
                                // Discrete hardware toggle/selector: render crisp Studio pill badge
                                let mut vbuf = [b' '; 11];
                                format_param_right(&d, val, sel_cat, &mut vbuf);
                                let pill_bg = if state.param_editing && is_cur {
                                    EDIT_BG
                                } else {
                                    DIM_PILL
                                };
                                let pill_border = if state.param_editing && is_cur {
                                    AMBER
                                } else if is_cur {
                                    CYAN
                                } else {
                                    block_col
                                };
                                lcd_draw_rect(152, y + 4, 154, 22, pill_bg);
                                draw_box_outline(152, y + 4, 154, 22, 1, pill_border);
                                lcd_draw_bytes(
                                    160,
                                    y + 8,
                                    &vbuf,
                                    if state.param_editing && is_cur { AMBER } else { WHITE },
                                    pill_bg,
                                    2,
                                );
                            } else {
                                let mut vbuf = [b' '; 7];
                                format_param_right(&d, val, sel_cat, &mut vbuf);
                                lcd_draw_bytes(
                                    150,
                                    y + 8,
                                    &vbuf,
                                    if state.param_editing && is_cur { AMBER } else if is_cur { WHITE } else { CYAN },
                                    row_bg,
                                    2,
                                );

                                let pct = (opengp150_core::param_to_norm(&d, val) * 62.0) as u16;
                                draw_h_bar(
                                    242,
                                    y + 11,
                                    62,
                                    8,
                                    pct,
                                    if state.param_editing && is_cur { AMBER } else { block_col },
                                    DIM_PILL,
                                );
                            }
                        }
                    }
                }
            }
            UiPage::EditChain => {
                let prev_sel = (prev.selected_block as usize).min(11);
                let prev_sel_cat = (prev.block_categories[prev_sel] as usize).min(12);
                let prev_sel_route = prev.block_routes[prev_sel].min(2);
                let sel_empty = ((state.empty_mask >> sel) & 1) != 0;
                let prev_sel_empty = ((prev.empty_mask >> prev_sel) & 1) != 0;
                let sel_on = !sel_empty && ((state.active_mask >> sel) & 1) != 0;
                let prev_sel_on = !prev_sel_empty && ((prev.active_mask >> prev_sel) & 1) != 0;
                let sel_route = state.block_routes[sel].min(2);
                let sel_pos = state.order.iter().position(|&s| (s as usize).min(11) == sel).unwrap_or(0);
                let prev_pos = prev.order.iter().position(|&s| (s as usize).min(11) == prev_sel).unwrap_or(0);
                let sel_is_mix = !sel_empty && ((state.amp_mix_mask >> sel) & 1) != 0;
                let sel_accent = if sel_empty {
                    EMPTY_COL
                } else if sel_is_mix {
                    AMP_MIX_COL
                } else {
                    BLOCK_COLORS[sel_cat]
                };

                if redraw_all {
                    lcd_draw_rect(8, 32, 304, 22, CARD_BG);
                    lcd_draw_bytes(14, 39, b"PARA:Sel  Push/EDIT:On  BACK:Exit", MUTED, CARD_BG, 1);
                    lcd_draw_rect(8, 138, 304, 94, CARD_BG);
                    draw_box_outline(8, 138, 304, 94, 1, BORDER);
                }

                // 12 chain icon tiles in `state.order` (y=60..130)
                for pos in 0..12usize {
                    let col = (pos % 6) as u16;
                    let row = (pos / 6) as u16;
                    let bx = 16 + col * 49;
                    let by = 60 + row * 36;

                    let slot = (state.order[pos] as usize).min(11);
                    let cat = (state.block_categories[slot] as usize).min(12);
                    let route = state.block_routes[slot].min(2);
                    let is_empty = ((state.empty_mask >> slot) & 1) != 0;
                    let is_mix = !is_empty && ((state.amp_mix_mask >> slot) & 1) != 0;
                    let on = !is_empty && ((state.active_mask >> slot) & 1) != 0;
                    let is_sel = slot == sel;

                    let p_slot = (prev.order[pos] as usize).min(11);
                    let p_cat = (prev.block_categories[p_slot] as usize).min(12);
                    let p_route = prev.block_routes[p_slot].min(2);
                    let was_empty = ((prev.empty_mask >> p_slot) & 1) != 0;
                    let was_mix = !was_empty && ((prev.amp_mix_mask >> p_slot) & 1) != 0;
                    let was_on = !was_empty && ((prev.active_mask >> p_slot) & 1) != 0;
                    let was_sel = p_slot == prev_sel;

                    let pill_changed = redraw_all
                        || slot != p_slot
                        || cat != p_cat
                        || route != p_route
                        || on != was_on
                        || is_empty != was_empty
                        || is_mix != was_mix;
                    if pill_changed {
                        if is_empty {
                            lcd_draw_rect(bx, by, 44, 30, BG);
                            draw_box_outline(bx, by, 44, 30, 1, EMPTY_COL);
                            lcd_draw_bytes(bx + 13, by + 11, b"---", EMPTY_COL, BG, 1);
                        } else {
                            let base_col = if is_mix { AMP_MIX_COL } else { BLOCK_COLORS[cat] };
                            let col_fg = if on { base_col } else { dim_rgb565(base_col) };
                            let tbg = if on { TILE_BG } else { TILE_BYP_BG };
                            lcd_draw_rect(bx, by, 44, 30, tbg);
                            draw_box_outline(bx, by, 44, 30, 1, col_fg);
                            lcd_draw_rect(bx + 1, by + 1, 42, 2, col_fg);
                            let icon_idx = if is_mix { 12 } else { cat };
                            lcd_draw_icon_16x12(bx + 14, by + 5, &BLOCK_ICONS_16X12[icon_idx], col_fg, tbg);
                            let tag = if is_mix { b"MIX" } else { BLOCK_NAMES[cat] };
                            lcd_draw_bytes(bx + 13, by + 19, tag, if on { WHITE } else { MUTED }, tbg, 1);
                            if route == 1 {
                                lcd_draw_rect(bx + 2, by + 27, 18, 2, CYAN);
                            } else if route == 2 {
                                lcd_draw_rect(bx + 24, by + 27, 18, 2, AMBER);
                            }
                        }
                    }
                    if redraw_all || pill_changed || is_sel != was_sel {
                        draw_box_outline(bx - 2, by - 2, 48, 34, 2, if is_sel { WHITE } else { BG });
                        if col > 0 {
                            lcd_draw_rect(bx - 5, by + 14, 3, 2, WIRE);
                        }
                    }
                }

                if redraw_all
                    || sel != prev_sel
                    || sel_cat != prev_sel_cat
                    || sel_on != prev_sel_on
                    || sel_pos != prev_pos
                    || sel_empty != prev_sel_empty
                {
                    let icon_idx = if sel_empty { 13 } else if sel_is_mix { 12 } else { sel_cat };
                    lcd_draw_icon_16x12(16, 146, &BLOCK_ICONS_16X12[icon_idx], sel_accent, CARD_BG);
                    let mut hdr = *b"POS:01/12  SLOT:01  [ON ]  ";
                    format_u16_pad((sel_pos + 1) as u16, &mut hdr[4..6], 2);
                    format_u16_pad((sel + 1) as u16, &mut hdr[16..18], 2);
                    if sel_empty {
                        hdr[20..27].copy_from_slice(b"[EMPTY]");
                    } else if !sel_on {
                        hdr[21..24].copy_from_slice(b"OFF");
                    }
                    let hdr_col = if sel_empty { MUTED } else if sel_on { GREEN } else { AMBER };
                    lcd_draw_bytes(42, 148, &hdr, hdr_col, CARD_BG, 1);
                }
                if redraw_all || sel_pos != prev_pos {
                    let mut ord_line = *b"K1 ORDER : Pos 01/12 (Swap L/R)   ";
                    format_u16_pad((sel_pos + 1) as u16, &mut ord_line[15..17], 2);
                    lcd_draw_bytes(18, 174, &ord_line, WHITE, CARD_BG, 1);
                }
                if redraw_all || sel != prev_sel || sel_cat != prev_sel_cat || sel_empty != prev_sel_empty {
                    if sel_empty {
                        lcd_draw_bytes(18, 192, b"K2 TYPE  : EMPTY (None - 0% DSP)  ", MUTED, CARD_BG, 1);
                    } else {
                        let mut typ_line = *b"K2 TYPE  : NAM  (Stack Any Type)  ";
                        typ_line[11..14].copy_from_slice(if sel_is_mix { b"MIX" } else { BLOCK_NAMES[sel_cat] });
                        lcd_draw_bytes(18, 192, &typ_line, CYAN, CARD_BG, 1);
                    }
                }
                if redraw_all || sel != prev_sel || sel_route != prev_sel_route {
                    let r_desc: &[u8; 22] = match sel_route {
                        1 => b"L Only  (Left Out)    ",
                        2 => b"R Only  (Right Out)   ",
                        _ => b"L+R     (Stereo/Both) ",
                    };
                    let mut rt_line = *b"K3 ROUTE : L+R     (Stereo/Both)  ";
                    rt_line[11..33].copy_from_slice(r_desc);
                    lcd_draw_bytes(
                        18,
                        210,
                        &rt_line,
                        match sel_route {
                            1 => CYAN,
                            2 => AMBER,
                            _ => GREEN,
                        },
                        CARD_BG,
                        1,
                    );
                }
            }
            UiPage::GlobalMenu => {
                if redraw_all {
                    lcd_draw_rect(8, 34, 304, 26, CARD_BG);
                }
                let g = state.global;
                let cursor = (state.global_cursor as usize).min(GLOBAL_MENU_ITEMS - 1);
                let prev_cursor = (prev.global_cursor as usize).min(GLOBAL_MENU_ITEMS - 1);
                let show_eq_plot = cursor == 11;
                let prev_show_eq_plot = !redraw_all && prev_cursor == 11;

                if redraw_all || state.param_editing != prev.param_editing || show_eq_plot != prev_show_eq_plot {
                    lcd_draw_rect(12, 36, 200, 22, CARD_BG);
                    let (hint, col): (&[u8; 32], u16) = if state.param_editing {
                        (b"EDITING VALUE (PARA/KNOB, Push) ", AMBER)
                    } else if show_eq_plot {
                        (b"GLOBAL PARAMETRIC EQ (Press>)   ", CYAN)
                    } else {
                        (b"GLOBAL MENU (PARA:Sel Push:Edit)", MUTED)
                    };
                    lcd_draw_bytes(14, 43, hint, col, CARD_BG, 1);
                }

                if show_eq_plot {
                    if redraw_all
                        || !prev_show_eq_plot
                        || !global_item_eq(11, g, &prev.global)
                    {
                        draw_mini_global_eq_curve(214, 36, 94, 22, g, DIM_PILL, BORDER, CYAN, MUTED);
                    }
                } else if redraw_all
                    || prev_show_eq_plot
                    || state.exp_raw != prev.exp_raw
                    || state.exp_pct != prev.exp_pct
                {
                    lcd_draw_rect(214, 36, 94, 22, CARD_BG);
                    let mut exp_hdr = *b"EXP:0000 000%";
                    format_u16_pad(state.exp_raw.min(4095), &mut exp_hdr[4..8], 4);
                    format_u16_pad(state.exp_pct.min(100) as u16, &mut exp_hdr[9..12], 3);
                    lcd_draw_bytes(222, 43, &exp_hdr, CYAN, CARD_BG, 1);
                }

                let visible = 5usize;
                let scroll = cursor.saturating_sub(visible - 1);
                let prev_scroll = prev_cursor.saturating_sub(visible - 1);

                for row in 0..visible {
                    let y = 66 + (row as u16) * 33;
                    let idx = scroll + row;
                    let is_cur = idx == cursor;
                    let was_cur = !redraw_all && idx == prev_cursor;
                    let row_bg = if is_cur && state.param_editing {
                        EDIT_BG
                    } else if is_cur {
                        ROW_SEL_BG
                    } else {
                        CARD_BG
                    };

                    let row_bg_changed = redraw_all
                        || scroll != prev_scroll
                        || (is_cur != was_cur)
                        || ((is_cur || was_cur) && state.param_editing != prev.param_editing);

                    let (name, val_txt): (&[u8], [u8; 8]) = match idx {
                        0 => (b"Input dB  ", fmt_i32_8(g.input_level_db as i32)),
                        1 => (b"Output Vol", fmt_i32_8(g.output_vol as i32)),
                        2 => (b"No-Cab L  ", fmt_bool_8(g.no_cab_left)),
                        3 => (b"No-Cab R  ", fmt_bool_8(g.no_cab_right)),
                        4 => (b"USB Mode  ", match g.usb_mode { 0 => *b"Normal  ", 1 => *b"DryOut  ", _ => *b"Reamp   " }),
                        5 => (b"USB Play  ", fmt_i32_8(g.usb_audio_vol as i32)),
                        6 => (b"USB Rec   ", fmt_i32_8(g.usb_rec_vol as i32)),
                        7 => (b"Bluetooth ", fmt_bool_8(state.bt_active)),
                        8 => (b"BT Vol    ", fmt_i32_8(g.bt_vol as i32)),
                        9 => (b"MIDI Ch   ", if g.midi_channel == 0 { *b"Omni    " } else { fmt_i32_8(g.midi_channel as i32) }),
                        10 => (b"MIDI Src  ", match g.midi_in_source {
                            0 => *b"TRS IN  ",
                            1 => *b"USB     ",
                            2 => *b"BT MIDI ",
                            _ => *b"All     ",
                        }),
                        11 => (
                            b"Global EQ ",
                            if !g.eq_enabled {
                                *b"OFF    >"
                            } else if g.eq_post {
                                *b"ON PST >"
                            } else {
                                *b"ON PRE >"
                            },
                        ),
                        12 => (b"EXP Pedal ", *b"OPEN >  "),
                        13 => (b"HP Out    ", if g.hp_mode == 0 { *b"TRS     " } else { *b"TRRS    " }),
                        14 => (b"USB Chrg  ", match g.usb_charge { 0 => *b"Charge  ", 1 => *b"NoPower ", _ => *b"Reverse " }),
                        15 => (b"CPU Mode  ", match g.cpu_mode {
                            0 => *b"AUTO    ",
                            1 => *b"ECO 528 ",
                            2 => *b"STK 600 ",
                            3 => *b"BST 720 ",
                            4 => *b"TRB 792 ",
                            _ => *b"EXT 864 ",
                        }),
                        16 => (b"Screen Brt", fmt_pct_8(g.lcd_brightness)),
                        17 => (b"FS Mode   ", match g.footswitch_mode {
                            0 => *b"Patch   ",
                            1 => *b"Stomp   ",
                            2 => *b"Scenes  ",
                            _ => *b"Hybrid  ",
                        }),
                        18 => (b"MIDI TX   ", fmt_bool_8(g.midi_tx_feedback)),
                        19 => (b"MIDI Clk  ", fmt_bool_8(g.midi_clock_sync)),
                        20 => (b"Auto Save ", fmt_bool_8(g.auto_save_preset)),
                        21 => (
                            b"Knob Step ",
                            if g.fine_param_step { *b"Fine 0.1" } else { *b"Norm 1.0" },
                        ),
                        22 => (b"Looper    ", *b"OPEN >  "),
                        23 => (b"Help Guide", *b"OPEN >  "),
                        _ => (b"DFU Mode  ", *b"REBOOT >"),
                    };

                    if row_bg_changed {
                        lcd_draw_rect(8, y, 304, 30, row_bg);
                        if is_cur {
                            draw_box_outline(
                                8,
                                y,
                                304,
                                30,
                                1,
                                if state.param_editing { AMBER } else { CYAN },
                            );
                        }
                        if row < 3 {
                            let ktag = [b'K', b'1' + (row as u8)];
                            lcd_draw_bytes(14, y + 11, &ktag, AMBER, row_bg, 1);
                        }
                        lcd_draw_bytes(38, y + 8, name, WHITE, row_bg, 2);
                    }

                    let val_changed = if idx == 7 {
                        state.bt_active != prev.bt_active
                    } else {
                        !global_item_eq(idx, g, &prev.global)
                    };
                    if row_bg_changed || val_changed {
                        let val_col = if matches!(idx, 11 | 12) || idx >= 20 {
                            AMBER
                        } else if is_cur {
                            CYAN
                        } else {
                            GREEN
                        };
                        lcd_draw_bytes(204, y + 8, &val_txt, val_col, row_bg, 2);
                    }
                }
            }
            UiPage::GlobalEqMenu => {
                let g = state.global;
                let cursor = (state.global_eq_cursor as usize).min(GLOBAL_EQ_MENU_ITEMS - 1);
                let prev_cursor = (prev.global_eq_cursor as usize).min(GLOBAL_EQ_MENU_ITEMS - 1);
                if redraw_all || !global_item_eq(11, g, &prev.global) {
                    draw_mini_global_eq_curve(8, 32, 304, 58, g, DIM_PILL, BORDER, CYAN, MUTED);
                }
                let visible = 4usize;
                let scroll = cursor.saturating_sub(visible - 1);
                let prev_scroll = prev_cursor.saturating_sub(visible - 1);
                for row in 0..visible {
                    let y = 96 + (row as u16) * 34;
                    let idx = scroll + row;
                    let is_cur = idx == cursor;
                    let was_cur = !redraw_all && idx == prev_cursor;
                    let row_bg = if is_cur && state.param_editing {
                        EDIT_BG
                    } else if is_cur {
                        ROW_SEL_BG
                    } else {
                        CARD_BG
                    };
                    let row_bg_changed = redraw_all
                        || scroll != prev_scroll
                        || (is_cur != was_cur)
                        || ((is_cur || was_cur) && state.param_editing != prev.param_editing);
                    let (name, val_txt): (&[u8], [u8; 8]) = match idx {
                        0 => (b"EQ Enable ", fmt_bool_8(g.eq_enabled)),
                        1 => (b"EQ Pos    ", if g.eq_post { *b"POST    " } else { *b"PRE     " }),
                        2 => (b"Low Cut   ", fmt_freq_8(g.eq_low_cut_hz)),
                        3 => (b"High Cut  ", fmt_freq_8(g.eq_high_cut_hz)),
                        4 => (b"B1 Type   ", if (g.eq_band_types & 1) == 0 { *b"LowShlf " } else { *b"Peak    " }),
                        5 => (b"B1 Freq   ", fmt_freq_8(g.eq_bands[0].freq_hz)),
                        6 => (b"B1 Gain   ", fmt_tenth_8(g.eq_bands[0].gain_db10 as i32, true, b"dB")),
                        7 => (b"B1 Q      ", fmt_tenth_8(g.eq_bands[0].q_x10 as i32, false, b"")),
                        8 => (b"B2 Freq   ", fmt_freq_8(g.eq_bands[1].freq_hz)),
                        9 => (b"B2 Gain   ", fmt_tenth_8(g.eq_bands[1].gain_db10 as i32, true, b"dB")),
                        10 => (b"B2 Q      ", fmt_tenth_8(g.eq_bands[1].q_x10 as i32, false, b"")),
                        11 => (b"B3 Freq   ", fmt_freq_8(g.eq_bands[2].freq_hz)),
                        12 => (b"B3 Gain   ", fmt_tenth_8(g.eq_bands[2].gain_db10 as i32, true, b"dB")),
                        13 => (b"B3 Q      ", fmt_tenth_8(g.eq_bands[2].q_x10 as i32, false, b"")),
                        14 => (b"B4 Type   ", if (g.eq_band_types & 2) == 0 { *b"HiShlf  " } else { *b"Peak    " }),
                        15 => (b"B4 Freq   ", fmt_freq_8(g.eq_bands[3].freq_hz)),
                        16 => (b"B4 Gain   ", fmt_tenth_8(g.eq_bands[3].gain_db10 as i32, true, b"dB")),
                        _ => (b"B4 Q      ", fmt_tenth_8(g.eq_bands[3].q_x10 as i32, false, b"")),
                    };
                    if row_bg_changed {
                        lcd_draw_rect(8, y, 304, 30, row_bg);
                        if is_cur {
                            draw_box_outline(
                                8,
                                y,
                                304,
                                30,
                                1,
                                if state.param_editing { AMBER } else { CYAN },
                            );
                        }
                        if row < 3 {
                            let ktag = [b'K', b'1' + (row as u8)];
                            lcd_draw_bytes(14, y + 11, &ktag, AMBER, row_bg, 1);
                        }
                        lcd_draw_bytes(38, y + 8, name, WHITE, row_bg, 2);
                    }
                    if row_bg_changed || !global_eq_item_eq(idx, g, &prev.global) {
                        let val_col = if is_cur { CYAN } else { GREEN };
                        lcd_draw_bytes(204, y + 8, &val_txt, val_col, row_bg, 2);
                    }
                }
            }
            UiPage::ExpMenu => {
                if redraw_all || cal_mode_changed {
                    lcd_draw_rect(8, 34, 304, 26, CARD_BG);
                }
                let in_cal = state.exp_cal_step != 0;
                let was_in_cal = !redraw_all && prev.exp_cal_step != 0;
                let g = state.global;
                if redraw_all
                    || cal_mode_changed
                    || state.param_editing != prev.param_editing
                    || state.exp_draft_dirty != prev.exp_draft_dirty
                    || in_cal != was_in_cal
                {
                    let (hint, col): (&[u8; 32], u16) = if in_cal {
                        (b"EXP CALIBRATION  BACK:Cancel    ", AMBER)
                    } else if state.param_editing {
                        (b"EDITING (Push:Apply BACK:Undo)  ", AMBER)
                    } else if state.exp_draft_dirty {
                        (b"PENDING (Push:Apply BACK:Apply) ", AMBER)
                    } else {
                        (b"EXP PEDAL (PARA:Sel Push:Edit)  ", MUTED)
                    };
                    lcd_draw_bytes(14, 43, hint, col, CARD_BG, 1);
                }

                let cal_tgt = state.exp_cal_target.min(1);
                let cal_raw = if cal_tgt == 0 { state.exp_raw } else { state.exp2_raw };
                let cal_pct = if cal_tgt == 0 { state.exp_pct } else { state.exp2_pct };
                if in_cal {
                    if redraw_all
                        || cal_mode_changed
                        || cal_raw != (if prev.exp_cal_target == 0 { prev.exp_raw } else { prev.exp2_raw })
                        || cal_pct != (if prev.exp_cal_target == 0 { prev.exp_pct } else { prev.exp2_pct })
                        || state.exp_cal_target != prev.exp_cal_target
                    {
                        let mut exp_hdr = *b"EXP:0000 000%";
                        format_u16_pad(cal_raw.min(4095), &mut exp_hdr[4..8], 4);
                        format_u16_pad(cal_pct.min(100) as u16, &mut exp_hdr[9..12], 3);
                        lcd_draw_bytes(222, 43, &exp_hdr, CYAN, CARD_BG, 1);
                    }
                } else if redraw_all
                    || cal_mode_changed
                    || state.exp_pct != prev.exp_pct
                    || state.exp2_pct != prev.exp2_pct
                    || g.exp_source != prev.global.exp_source
                    || g.ext_jack_mode != prev.global.ext_jack_mode
                    || g.exp_curve != prev.global.exp_curve
                    || g.exp_invert != prev.global.exp_invert
                    || g.exp_auto_engage != prev.global.exp_auto_engage
                    || g.exp2_auto_engage != prev.global.exp2_auto_engage
                {
                    let show_exp2 = g.exp_source == 1 && g.ext_jack_mode == 1;
                    let mut exp_hdr = if show_exp2 { *b"E2:000%" } else { *b"E1:000%" };
                    let live_pct = if show_exp2 { state.exp2_pct } else { state.exp_pct };
                    let auto_thr = if show_exp2 { g.exp2_auto_engage } else { g.exp_auto_engage };
                    format_u16_pad(live_pct.min(100) as u16, &mut exp_hdr[3..6], 3);
                    lcd_draw_bytes(204, 43, &exp_hdr, CYAN, CARD_BG, 1);
                    draw_mini_exp_curve(250, 36, 58, 22, g, live_pct, auto_thr, DIM_PILL, BORDER, CYAN, AMBER, GREEN);
                }

                if in_cal {
                    if redraw_all {
                        lcd_draw_rect(8, 66, 304, 162, CARD_BG);
                        draw_box_outline(8, 66, 304, 162, 1, AMBER);
                        lcd_draw_bytes(212, 138, b"RANGE: 0..4095", MUTED, CARD_BG, 1);
                        lcd_draw_bytes(18, 206, b"PARA/EDIT/SAVE: Capture  BACK:Exit", GREEN, CARD_BG, 1);
                    }
                    if redraw_all
                        || state.exp_cal_step != prev.exp_cal_step
                        || state.exp_cal_target != prev.exp_cal_target
                    {
                        let (title, instr): (&[u8; 20], &[u8; 36]) = match (cal_tgt, state.exp_cal_step) {
                            (0, 1) => (
                                b"STEP 1/2: EXP1 HEEL ",
                                b"Move BUILT-IN EXP ALL THE WAY DOWN  ",
                            ),
                            (0, _) => (
                                b"STEP 2/2: EXP1 TOE  ",
                                b"Move BUILT-IN EXP ALL THE WAY FWD   ",
                            ),
                            (_, 1) => (
                                b"STEP 1/2: EXP2 HEEL ",
                                b"Move EXT EXP2 ALL THE WAY DOWN      ",
                            ),
                            (_, _) => (
                                b"STEP 2/2: EXP2 TOE  ",
                                b"Move EXT EXP2 ALL THE WAY FORWARD   ",
                            ),
                        };
                        lcd_draw_bytes(18, 78, title, AMBER, CARD_BG, 2);
                        lcd_draw_bytes(18, 108, instr, WHITE, CARD_BG, 1);
                    }
                    let prev_cal_raw = if prev.exp_cal_target == 0 { prev.exp_raw } else { prev.exp2_raw };
                    if redraw_all || cal_raw != prev_cal_raw || state.exp_cal_target != prev.exp_cal_target {
                        let mut raw_buf = *b"RAW ADC: 0000";
                        format_u16_pad(cal_raw.min(4095), &mut raw_buf[9..13], 4);
                        lcd_draw_bytes(18, 132, &raw_buf, CYAN, CARD_BG, 2);

                        let fill_w = ((cal_raw.min(4095) as u32 * 284) / 4095) as u16;
                        draw_h_bar(18, 160, 284, 14, fill_w, BLUE, DIM_PILL);
                    }
                    let cal_min = if cal_tgt == 0 { g.exp_cal_min } else { g.exp2_cal_min };
                    let cal_max = if cal_tgt == 0 { g.exp_cal_max } else { g.exp2_cal_max };
                    let prev_min = if prev.exp_cal_target == 0 {
                        prev.global.exp_cal_min
                    } else {
                        prev.global.exp2_cal_min
                    };
                    let prev_max = if prev.exp_cal_target == 0 {
                        prev.global.exp_cal_max
                    } else {
                        prev.global.exp2_cal_max
                    };
                    if redraw_all
                        || cal_min != prev_min
                        || cal_max != prev_max
                        || state.exp_cal_step != prev.exp_cal_step
                        || state.exp_cal_target != prev.exp_cal_target
                    {
                        let mut cal_line = *b"CAL MIN: 0000    MAX: 0000  ";
                        format_u16_pad(cal_min.min(4095), &mut cal_line[9..13], 4);
                        format_u16_pad(cal_max.min(4095), &mut cal_line[22..26], 4);
                        lcd_draw_bytes(18, 184, &cal_line, WHITE, CARD_BG, 1);
                    }
                } else {
                    let cursor = (state.exp_cursor as usize).min(EXP_MENU_ITEMS - 1);
                    let visible = 5usize;
                    let scroll = cursor.saturating_sub(visible - 1);

                    let prev_cursor = (prev.exp_cursor as usize).min(EXP_MENU_ITEMS - 1);
                    let prev_scroll = prev_cursor.saturating_sub(visible - 1);

                    let fmt_target = |tgt: u8| -> [u8; 8] {
                        match tgt {
                            0 => *b"Preset  ",
                            1 => *b"Wah Pos ",
                            2 => *b"Vol Blk ",
                            3 => *b"Out Vol ",
                            4 => *b"AmpGain ",
                            5 => *b"Dly Mix ",
                            7 => *b"Whammy  ",
                            _ => *b"Off     ",
                        }
                    };

                    for row in 0..visible {
                        let y = 66 + (row as u16) * 33;
                        let idx = scroll + row;
                        let is_cur = idx == cursor;
                        let was_cur = !redraw_all && idx == prev_cursor;
                        let row_bg = if is_cur && state.param_editing {
                            EDIT_BG
                        } else if is_cur {
                            ROW_SEL_BG
                        } else {
                            CARD_BG
                        };

                        let row_bg_changed = redraw_all
                            || scroll != prev_scroll
                            || (is_cur != was_cur)
                            || ((is_cur || was_cur) && state.param_editing != prev.param_editing);

                        let (name, val_txt): (&[u8], [u8; 8]) = match idx {
                            0 => (
                                b"EXP Source",
                                match g.exp_source {
                                    0 => *b"BuiltIn ",
                                    1 => *b"Ext EXP ",
                                    _ => *b"Both    ",
                                },
                            ),
                            1 => (
                                b"EXP/FS IN ",
                                match g.ext_jack_mode {
                                    0 => *b"Dual FS ",
                                    1 => *b"Ext EXP ",
                                    _ => *b"TRS MIDI",
                                },
                            ),
                            2 => (b"EXP1 Tgt  ", fmt_target(g.exp_target)),
                            3 => (b"EXP1 Min  ", fmt_i32_8(g.exp_cal_min as i32)),
                            4 => (b"EXP1 Max  ", fmt_i32_8(g.exp_cal_max as i32)),
                            5 => (b"EXP1 Cal  ", *b"CALIB > "),
                            6 => (b"EXP2 Tgt  ", fmt_target(g.exp2_target)),
                            7 => (b"EXP2 Min  ", fmt_i32_8(g.exp2_cal_min as i32)),
                            8 => (b"EXP2 Max  ", fmt_i32_8(g.exp2_cal_max as i32)),
                            9 => (b"EXP2 Cal  ", *b"CALIB > "),
                            10 => (
                                b"EXP Curve ",
                                match g.exp_curve {
                                    1 => *b"Log     ",
                                    2 => *b"Exp     ",
                                    3 => *b"S-Curve ",
                                    _ => *b"Linear  ",
                                },
                            ),
                            11 => (b"EXP Inv   ", fmt_bool_8(g.exp_invert)),
                            12 => (b"E1 AutoEng", fmt_auto_eng_8(g.exp_auto_engage)),
                            _ => (b"E2 AutoEng", fmt_auto_eng_8(g.exp2_auto_engage)),
                        };

                        if row_bg_changed {
                            lcd_draw_rect(8, y, 304, 30, row_bg);
                            if is_cur {
                                draw_box_outline(
                                    8,
                                    y,
                                    304,
                                    30,
                                    1,
                                    if state.param_editing { AMBER } else { CYAN },
                                );
                            }
                            if row < 3 {
                                let ktag = [b'K', b'1' + (row as u8)];
                                lcd_draw_bytes(14, y + 11, &ktag, AMBER, row_bg, 1);
                            }
                            lcd_draw_bytes(38, y + 8, name, WHITE, row_bg, 2);
                        }

                        if row_bg_changed
                            || (is_cur && state.exp_draft_dirty != prev.exp_draft_dirty)
                            || !exp_item_eq(idx, g, &prev.global)
                        {
                            let val_col = if idx == 5 || idx == 9 || (is_cur && (state.param_editing || state.exp_draft_dirty)) {
                                AMBER
                            } else if is_cur {
                                CYAN
                            } else {
                                GREEN
                            };
                            lcd_draw_bytes(204, y + 8, &val_txt, val_col, row_bg, 2);
                        }
                    }
                }
            }
            UiPage::StompGig => {
                if redraw_all
                    || state.slot != prev.slot
                    || preset_name != prev.preset_name
                    || state.global.footswitch_mode != prev.global.footswitch_mode
                    || state.midi_learn_active != prev.midi_learn_active
                    || state.clock_bpm != prev.clock_bpm
                {
                    lcd_draw_rect(6, 28, 308, 17, TOP_BG);
                    let mut pbuf = [b'P', b'0', b'0', b'1', b' '];
                    format_u16_pad(
                        opengp150_core::normalize_preset_slot(state.slot),
                        &mut pbuf[1..4],
                        3,
                    );
                    lcd_draw_bytes(10, 32, &pbuf[..4], AMBER, TOP_BG, 1);
                    lcd_draw_bytes(40, 32, &preset_name[..10], WHITE, TOP_BG, 1);
                    if state.midi_learn_active {
                        lcd_draw_bytes(112, 32, b"MIDI LEARN: PRESS!", BG, AMBER, 1);
                    } else {
                        let (mode_txt, mode_col): (&[u8; 18], u16) = match state.global.footswitch_mode {
                            1 => (b"[STOMP MODE]      ", GREEN),
                            2 => (b"[SCENES S1-S4]    ", AMBER),
                            3 => (b"[HYBRID MODE]     ", CYAN),
                            _ => (b"[PATCH MODE]      ", MUTED),
                        };
                        lcd_draw_bytes(112, 32, mode_txt, mode_col, TOP_BG, 1);
                    }
                    let mut clk_buf = *b"CLK:---";
                    if state.clock_bpm >= 40 {
                        format_u16_pad(state.clock_bpm.min(999), &mut clk_buf[4..7], 3);
                    }
                    lcd_draw_bytes(
                        262,
                        32,
                        &clk_buf,
                        if state.clock_bpm >= 40 { CYAN } else { EMPTY_COL },
                        TOP_BG,
                        1,
                    );
                }

                let hash_changed = cur_snap.stomp_cfg_hash != prev.stomp_cfg_hash;
                for idx in 0..opengp150_core::midi::STOMP_SLOT_COUNT {
                    let bit = 1u16 << idx;
                    let on = (state.stomp_active_mask & bit) != 0;
                    let was_on = (prev.stomp_active_mask & bit) != 0;
                    if !redraw_all && !hash_changed && on == was_on {
                        continue;
                    }
                    let stomp = &state.midi_cfg.stomps[idx];
                    let col = (idx % 4) as u16;
                    let row = (idx / 4) as u16;
                    let tx = 6 + col * 78;
                    let ty = 48 + row * 58;
                    let t0 = stomp.targets[0];
                    let base_col = match stomp.led_color {
                        1 => RED,
                        2 => GREEN,
                        3 => AMBER,
                        4 => BLUE,
                        5 => AMP_MIX_COL,
                        6 => CYAN,
                        _ => match t0.kind {
                            1 | 2 | 3 => BLOCK_COLORS[(state.block_categories[t0.slot.min(11) as usize] as usize).min(12)],
                            4 | 9 => GREEN,
                            5 => AMBER,
                            _ => CYAN,
                        },
                    };
                    let en = stomp.enabled;
                    let active_visual = en && on;
                    let led_col = if !en {
                        EMPTY_COL
                    } else if active_visual {
                        base_col
                    } else {
                        dim_rgb565(base_col)
                    };
                    let tile_bg = if active_visual { TILE_BG } else { TILE_BYP_BG };
                    let frame_col = if active_visual { base_col } else { BORDER };

                    lcd_draw_rect(tx, ty, 74, 54, tile_bg);
                    draw_box_outline(tx, ty, 74, 54, 1, frame_col);
                    lcd_draw_rect(tx + 1, ty + 1, 72, 5, led_col);

                    let mut hdr = [b' '; 11];
                    match idx {
                        0 => hdr[..4].copy_from_slice(b"FS A"),
                        1 => hdr[..4].copy_from_slice(b"FS B"),
                        _ => {
                            hdr[0] = b'M';
                            format_u16_pad((idx + 1) as u16, &mut hdr[1..3], 2);
                        }
                    }
                    if stomp.trigger_kind == 0 && idx < 2 {
                        hdr[8..10].copy_from_slice(b"HW");
                    } else {
                        hdr[6] = if stomp.trigger_kind == 2 { b'N' } else { b'C' };
                        format_u16_pad(stomp.trigger_num as u16, &mut hdr[7..10], 3);
                    }
                    lcd_draw_bytes(tx + 5, ty + 9, &hdr, if en { AMBER } else { EMPTY_COL }, tile_bg, 1);

                    let mut mid = [b' '; 11];
                    if !en {
                        copy_label(&mut mid, b"Disabled");
                    } else {
                        match t0.kind {
                            1 => {
                                let bname = BLOCK_NAMES[(state.block_categories[t0.slot.min(11) as usize] as usize).min(12)];
                                mid[..3].copy_from_slice(bname);
                                let extra = stomp.targets[1..].iter().filter(|t| t.kind != 0).count();
                                if extra > 0 {
                                    mid[4..6].copy_from_slice(b"+ ");
                                    mid[5] = b'0' + (extra as u8);
                                } else if t0.invert {
                                    mid[4..7].copy_from_slice(b"INV");
                                }
                            }
                            2 => copy_label(&mut mid, b"AMP A/B"),
                            3 => copy_label(&mut mid, b"BLK MODE"),
                            4 => copy_label(&mut mid, b"TAP BPM"),
                            5 => copy_label(&mut mid, b"TUNER"),
                            6 => copy_label(&mut mid, b"FS MODE"),
                            7 => copy_label(&mut mid, b"PRESET +"),
                            8 => copy_label(&mut mid, b"PRESET -"),
                            9 => copy_label(&mut mid, b"DRUMS"),
                            10 => {
                                copy_label(&mut mid, b"SCENE S1");
                                mid[7] = b'1' + t0.param.min(3);
                            }
                            11 => copy_label(&mut mid, b"SCENE +"),
                            12 => copy_label(&mut mid, b"SCENE -"),
                            13 => copy_label(&mut mid, b"LOOP REC"),
                            14 => copy_label(&mut mid, b"LOOP STP"),
                            _ => copy_label(&mut mid, b"Unmapped"),
                        }
                    }
                    lcd_draw_bytes(
                        tx + 5,
                        ty + 23,
                        &mid,
                        if active_visual { WHITE } else if en { MUTED } else { EMPTY_COL },
                        tile_bg,
                        1,
                    );

                    let mut foot = *b"[OFF]     L";
                    if !en {
                        foot.copy_from_slice(b"---     ---");
                    } else {
                        if active_visual {
                            foot[..5].copy_from_slice(b"[ON ]");
                        } else {
                            foot[..5].copy_from_slice(b"[BYP]");
                        }
                        foot[10] = match stomp.behavior {
                            1 => b'M',
                            2 => b'T',
                            _ => b'L',
                        };
                    }
                    lcd_draw_bytes(
                        tx + 5,
                        ty + 38,
                        &foot,
                        if active_visual { GREEN } else if en { MUTED } else { EMPTY_COL },
                        tile_bg,
                        1,
                    );
                }

                if redraw_all {
                    lcd_draw_bytes(
                        8,
                        224,
                        b"FSA+B(Hold):Mode  EDIT:Help  BACK:Home",
                        MUTED,
                        BG,
                        1,
                    );
                }
                if state.stomp_help_open && (redraw_all || !prev.stomp_help_open) {
                    lcd_draw_rect(14, 36, 292, 180, CARD_BG);
                    draw_box_outline(14, 36, 292, 180, 1, CYAN);
                    lcd_draw_bytes(24, 44, b"STOMP DECK GUIDE", AMBER, CARD_BG, 2);
                    lcd_draw_bytes(24, 68,  b"FSA+B Hold : Cycle Footswitch Mode", WHITE, CARD_BG, 1);
                    lcd_draw_bytes(24, 82,  b"             Patch/Stomp/Scenes/Hybrid", CYAN, CARD_BG, 1);
                    lcd_draw_bytes(24, 98,  b"FSA+B Tap  : Tuner On / Off", WHITE, CARD_BG, 1);
                    lcd_draw_bytes(24, 114, b"Scenes     : FSA=Prev Scn  FSB=Next Scn", MUTED, CARD_BG, 1);
                    lcd_draw_bytes(24, 130, b"Hybrid     : FSA=Next Pst  FSB=Next Scn", MUTED, CARD_BG, 1);
                    lcd_draw_bytes(24, 146, b"Home Screen: Hold FSA+B opens Looper", AMBER, CARD_BG, 1);
                    lcd_draw_bytes(24, 162, b"MIDI       : Map Scenes/Stomps in Suite", MUTED, CARD_BG, 1);
                    lcd_draw_bytes(24, 180, b"PARA: Rig Blocks   EDIT/BACK: Close", GREEN, CARD_BG, 1);
                }
            }
            UiPage::Looper => {
                use opengp150_core::looper::LooperState;
                let lp = state.looper;
                let plp = prev.looper;
                if redraw_all {
                    lcd_draw_rect(8, 34, 304, 184, CARD_BG);
                    draw_box_outline(8, 34, 304, 184, 1, BORDER);
                    lcd_draw_bytes(16, 44, b"SDRAM HARDWARE LOOPER", CYAN, CARD_BG, 2);
                    lcd_draw_bytes(16, 178, b"K1:Route  K2:Level  K3:Feedback", AMBER, CARD_BG, 1);
                    lcd_draw_bytes(16, 194, b"FSA:Rec/Play/Odub  FSB:Stop/Hold:Clr", MUTED, CARD_BG, 1);
                    lcd_draw_bytes(16, 224, b"PARA:Undo   FSA+B(Hold)/BACK:Home", MUTED, BG, 1);
                }
                if redraw_all || lp.state != plp.state || lp.stereo_hw != plp.stereo_hw {
                    let (tag, bg_c) = match lp.state {
                        LooperState::Recording => (*b" REC  ", RED),
                        LooperState::Playing => (*b" PLAY ", GREEN),
                        LooperState::Overdubbing => (*b" ODUB ", AMBER),
                        LooperState::Stopped => (*b" STOP ", MUTED),
                        LooperState::Empty => (*b"EMPTY ", EMPTY_COL),
                    };
                    lcd_draw_rect(16, 72, 92, 26, bg_c);
                    lcd_draw_bytes(22, 78, &tag, BG, bg_c, 2);
                    let ch_lbl = if lp.stereo_hw { b"180s ST" } else { b"180s MN" };
                    lcd_draw_bytes(246, 78, ch_lbl, MUTED, CARD_BG, 1);
                }
                if redraw_all
                    || lp.pos_ms / 100 != plp.pos_ms / 100
                    || lp.len_ms / 100 != plp.len_ms / 100
                    || lp.state != plp.state
                {
                    let fmt_mmss = |ms: u32, dst: &mut [u8; 5]| {
                        let secs = ms / 1000;
                        let m = (secs / 60).min(99) as u16;
                        let s = (secs % 60) as u16;
                        format_u16_pad(m, &mut dst[0..2], 2);
                        dst[2] = b':';
                        format_u16_pad(s, &mut dst[3..5], 2);
                    };
                    let mut tbuf = *b"00:00 / 00:00";
                    let mut p = [b'0'; 5];
                    let mut l = [b'0'; 5];
                    fmt_mmss(lp.pos_ms, &mut p);
                    fmt_mmss(if lp.len_ms > 0 { lp.len_ms } else { lp.max_ms }, &mut l);
                    tbuf[0..5].copy_from_slice(&p);
                    tbuf[8..13].copy_from_slice(&l);
                    lcd_draw_bytes(118, 78, &tbuf, WHITE, CARD_BG, 2);

                    let denom = if lp.state == LooperState::Recording {
                        lp.max_ms.max(1)
                    } else {
                        lp.len_ms.max(1)
                    };
                    let bar_w = (((lp.pos_ms.min(denom) as u64) * 280) / (denom as u64)).clamp(0, 280) as u16;
                    let fill_col = match lp.state {
                        LooperState::Recording => RED,
                        LooperState::Overdubbing => AMBER,
                        LooperState::Playing => GREEN,
                        _ => CYAN,
                    };
                    draw_box_outline(16, 108, 284, 14, 1, BORDER);
                    draw_h_bar(18, 110, 280, 10, bar_w, fill_col, BG);
                }
                if redraw_all
                    || lp.post_fx != plp.post_fx
                    || lp.level_pct != plp.level_pct
                    || lp.feedback_pct != plp.feedback_pct
                {
                    lcd_draw_rect(16, 134, 288, 28, CARD_BG);
                    let rt = if lp.post_fx { b"PostFX" } else { b"Pre-FX" };
                    lcd_draw_bytes(16, 140, rt, CYAN, CARD_BG, 2);
                    let mut lv = *b"LVL:000%";
                    format_u16_pad(lp.level_pct as u16, &mut lv[4..7], 3);
                    lcd_draw_bytes(106, 140, &lv, WHITE, CARD_BG, 2);
                    let mut fb = *b"FB:000%";
                    format_u16_pad(lp.feedback_pct as u16, &mut fb[3..6], 3);
                    lcd_draw_bytes(216, 140, &fb, GREEN, CARD_BG, 2);
                }
            }
            UiPage::DrumMenu => {
                if redraw_all || state.param_editing != prev.param_editing {
                    lcd_draw_rect(8, 32, 304, 20, CARD_BG);
                    let (hint, col): (&[u8], u16) = if state.param_editing {
                        (b"EDITING  PARA:Val  Push:Done", AMBER)
                    } else {
                        (b"HOLD DRUM/BACK:Home  FSA:Play FSB:Tap", MUTED)
                    };
                    lcd_draw_bytes(10, 38, hint, col, CARD_BG, 1);
                }
                if redraw_all {
                    lcd_draw_rect(8, 214, 304, 22, BG);
                    lcd_draw_bytes(16, 222, b"K1:Style  K2:BPM  K3:Level  FSB:Tap", AMBER, BG, 1);
                }
                let cursor = (state.drum_cursor as usize).min(DRUM_MENU_ITEMS - 1);
                let prev_cursor = (prev.drum_cursor as usize).min(DRUM_MENU_ITEMS - 1);
                for idx in 0..DRUM_MENU_ITEMS {
                    let y = 56 + (idx as u16) * 26;
                    let is_cur = idx == cursor;
                    let was_cur = !redraw_all && idx == prev_cursor;
                    let row_bg = if is_cur && state.param_editing {
                        EDIT_BG
                    } else if is_cur {
                        ROW_SEL_BG
                    } else {
                        CARD_BG
                    };
                    let row_bg_changed = redraw_all
                        || (is_cur != was_cur)
                        || ((is_cur || was_cur) && state.param_editing != prev.param_editing);
                    let val_changed = match idx {
                        0 => state.drum_enabled != prev.drum_enabled,
                        1 => state.drum_style != prev.drum_style,
                        2 => state.drum_bpm != prev.drum_bpm,
                        3 => state.drum_subdivision != prev.drum_subdivision,
                        4 => state.drum_volume != prev.drum_volume,
                        _ => state.drum_sync != prev.drum_sync,
                    };
                    if !row_bg_changed && !val_changed {
                        continue;
                    }
                    let (name, val_txt, base_col): (&[u8], [u8; 10], u16) = match idx {
                        0 => (
                            b"Play      ",
                            if state.drum_enabled { *b"ON        " } else { *b"OFF       " },
                            if state.drum_enabled { GREEN } else { MUTED },
                        ),
                        1 => (
                            b"Style     ",
                            match state.drum_style % opengp150_core::drums::DRUM_STYLE_COUNT {
                                0 => *b"Rock      ",
                                1 => *b"Funk      ",
                                2 => *b"Drum&Bass ",
                                3 => *b"Metal     ",
                                4 => *b"Pop       ",
                                5 => *b"Metronome ",
                                _ => *b"Punk      ",
                            },
                            CYAN,
                        ),
                        2 => {
                            let mut b = *b"120 BPM   ";
                            format_u16_pad((state.drum_bpm as u16).clamp(40, 250), &mut b[0..3], 3);
                            (b"Global BPM", b, WHITE)
                        }
                        3 => (
                            b"Division  ",
                            match state.drum_subdivision % opengp150_core::drums::DRUM_SUBDIV_COUNT {
                                1 => *b"1/8       ",
                                2 => *b"1/2       ",
                                3 => *b"1/8T      ",
                                4 => *b"1/16      ",
                                _ => *b"1/4       ",
                            },
                            CYAN,
                        ),
                        4 => {
                            let mut b = *b"  0%      ";
                            let v = state.drum_volume.min(100) as u16;
                            if v >= 100 {
                                b[0..3].copy_from_slice(b"100");
                            } else if v >= 10 {
                                b[1] = b'0' + ((v / 10) as u8);
                                b[2] = b'0' + ((v % 10) as u8);
                            } else {
                                b[2] = b'0' + (v as u8);
                            }
                            (b"Drum Level", b, GREEN)
                        }
                        _ => (
                            b"Tempo Sync",
                            if state.drum_sync { *b"ON        " } else { *b"OFF       " },
                            if state.drum_sync { GREEN } else { MUTED },
                        ),
                    };
                    if row_bg_changed {
                        lcd_draw_rect(8, y, 304, 23, row_bg);
                        if is_cur {
                            draw_box_outline(
                                8,
                                y,
                                304,
                                23,
                                1,
                                if state.param_editing { AMBER } else { CYAN },
                            );
                        }
                        let ktag_opt = match idx {
                            1 => Some(*b"K1"),
                            2 => Some(*b"K2"),
                            4 => Some(*b"K3"),
                            _ => None,
                        };
                        if let Some(ktag) = ktag_opt {
                            lcd_draw_bytes(14, y + 7, &ktag, AMBER, row_bg, 1);
                        }
                        lcd_draw_bytes(38, y + 4, name, WHITE, row_bg, 2);
                    } else {
                        lcd_draw_rect(178, y + 3, 126, 17, row_bg);
                    }
                    let val_col = if is_cur && state.param_editing {
                        AMBER
                    } else if is_cur {
                        CYAN
                    } else {
                        base_col
                    };
                    lcd_draw_bytes(180, y + 4, &val_txt, val_col, row_bg, 2);
                }
            }
            UiPage::HelpGuide => {
                let p = state.help_page.min(HELP_GUIDE_PAGES - 1);
                let page_changed = redraw_all || state.help_page != prev.help_page;
                let info_changed = p == 4
                    && (state.cpu_pct != prev.cpu_pct
                        || state.global.cpu_mode != prev.global.cpu_mode
                        || state.usb_configured != prev.usb_configured
                        || state.bt_active != prev.bt_active
                        || state.battery_pct != prev.battery_pct
                        || state.battery_charging != prev.battery_charging);
                if page_changed || info_changed {
                    if page_changed {
                        lcd_draw_rect(8, 34, 304, 184, CARD_BG);
                        draw_box_outline(8, 34, 304, 184, 1, CYAN);
                    }
                    if p == 4 {
                        if page_changed {
                            lcd_draw_bytes(16, 42, b"5/5 VERSION & FW INFO ", AMBER, CARD_BG, 2);
                        }
                        let ver = opengp150_core::FW_VERSION;
                        let ver_str = opengp150_core::FW_VERSION_STR;
                        let cpu_lbl: &[u8] = match state.global.cpu_mode {
                            0 => b"AUTO",
                            1 => b"ECO 528",
                            2 => b"STK 600",
                            3 => b"BST 720",
                            4 => b"TRB 792",
                            _ => b"EXT 864",
                        };
                        let mut l0 = HelpLineBuf::new();
                        l0.push_bytes(b"Firmware : OpenGP150 v");
                        l0.push_bytes(ver_str.as_bytes());

                        let mut l1 = HelpLineBuf::new();
                        l1.push_bytes(b"Release  : ");
                        l1.push_u32(ver[0] as u32);
                        l1.push_bytes(b".");
                        l1.push_u32(ver[1] as u32);
                        l1.push_bytes(b".");
                        l1.push_u32(ver[2] as u32);
                        l1.push_bytes(b" | ");
                        l1.push_channel_from_ver(ver_str.as_bytes());
                        l1.push_bytes(b" | GPL-3.0");

                        let mut l2 = HelpLineBuf::new();
                        l2.push_bytes(b"Target   : Valeton GP-150 (i.MX-RT1062)");

                        let mut l3 = HelpLineBuf::new();
                        l3.push_bytes(b"Core/Pkg : Cortex-M7F | HTFW v1 | OGPF");

                        let mut l4 = HelpLineBuf::new();
                        l4.push_bytes(b"Audio    : ");
                        l4.push_u32(state.sample_rate);
                        l4.push_bytes(b" Hz | ");
                        l4.push_u32(opengp150_core::AUDIO_BLOCK_SAMPLES as u32);
                        l4.push_bytes(b"-smp SAI1 TDM");

                        let mut l5 = HelpLineBuf::new();
                        l5.push_bytes(b"CPU Mode : ");
                        l5.push_bytes(cpu_lbl);
                        l5.push_bytes(b" | Load ");
                        l5.push_u32(state.cpu_pct as u32);
                        l5.push_bytes(b"%");

                        let mut l6 = HelpLineBuf::new();
                        l6.push_bytes(b"Status   : USB:");
                        l6.push_bytes(if state.usb_configured { b"ON " } else { b"OFF" });
                        l6.push_bytes(b" BT:");
                        l6.push_bytes(if state.bt_active { b"ON " } else { b"OFF" });
                        l6.push_bytes(b" BAT:");
                        if state.battery_pct <= 100 {
                            l6.push_u32(state.battery_pct as u32);
                            l6.push_bytes(b"%");
                            if state.battery_charging {
                                l6.push_bytes(b"+");
                            }
                        } else {
                            l6.push_bytes(b"--");
                        }

                        let mut l7 = HelpLineBuf::new();
                        l7.push_bytes(b"Source   : github.com/GalangKangin/OpenGP150");

                        let rows: [(bool, &[u8]); 8] = [
                            (page_changed, l0.as_padded()),
                            (page_changed, l1.as_padded()),
                            (page_changed, l2.as_padded()),
                            (page_changed, l3.as_padded()),
                            (page_changed, l4.as_padded()),
                            (page_changed || info_changed, l5.as_padded()),
                            (page_changed || info_changed, l6.as_padded()),
                            (page_changed, l7.as_padded()),
                        ];
                        for (li, (dirty, line)) in rows.iter().enumerate() {
                            if *dirty {
                                let ly = 68 + (li as u16) * 17;
                                let col = if li < 2 { CYAN } else { WHITE };
                                lcd_draw_bytes(16, ly, line, col, CARD_BG, 1);
                            }
                        }
                    } else {
                        let (ttl, lines): ([u8; 22], [&[u8]; 8]) = match p {
                            1 => (
                                *b"2/5 STOMP DECK & SCENE",
                                [
                                    b"Open Stomp Deck : Press BACK on Home",
                                    b"Cycle FS Mode   : Hold FSA+B in Stomp",
                                    b"  Patch  : Tap A=Pst- / B=Pst+",
                                    b"  Stomp  : Run Stomp Slots 1-2 & MIDI",
                                    b"  Scenes : A=Prev Scn / B=Next Scn",
                                    b"  Hybrid : A=Next Pst / B=Next Scene",
                                    b"Gapless Scenes  : Zero drop + keeps tails",
                                    b"Suite App       : Edit S1-S4 & 12 Maps",
                                ],
                            ),
                            2 => (
                                *b"3/5 3-MIN SDRAM LOOPER",
                                [
                                    b"Open Looper: Hold FSA+B on Home screen",
                                    b"             or Global Menu -> Looper",
                                    b"Exit Looper: Hold FSA+B or press BACK",
                                    b"FS A Tap   : Record -> Play -> Overdub",
                                    b"FS B Tap   : Stop   | FSB Hold: Clear",
                                    b"PARA Push  : Undo last overdub (45s)",
                                    b"K1 / K2 / K3: Pre/PostFX / Level / FB",
                                    b"MIDI CCs   : 60=Rec 61=Stp 62=Und 63=Lv",
                                ],
                            ),
                            3 => (
                                *b"4/5 MIDI, EXP & SYSTEM",
                                [
                                    b"Scenes MIDI : CC#69 (0..3) or Stomp",
                                    b"Any Param   : 12 CC Maps + Learn in App",
                                    b"EXP Pedal   : Global->EXP (draft + SAVE)",
                                    b"EQ Curve    : Global->Global EQ (K1..K3)",
                                    b"BT Audio    : Auto stereo/phase aligned",
                                    b"CPU Mode    : Auto / Eco / Turbo / 864",
                                    b"  EXT 864   : Session-only (safe boot)",
                                    b"USB Update  : Global->DFU + Suite Verify",
                                ],
                            ),
                            _ => (
                                *b"1/5 MAIN & FOOTSWITCH ",
                                [
                                    b"PARA Turn   : Select Block on Chain",
                                    b"PARA Push   : Open Block Parameters",
                                    b"K1 / K2 / K3: Quick Edit 1st 3 Params",
                                    b"EDIT Tap    : Toggle Selected Block",
                                    b"EDIT Hold   : Chain Order / Model Edit",
                                    b"FSA / FSB   : Step Preset- / Preset+",
                                    b"FSA+B Tap   : Toggle Chromatic Tuner",
                                    b"DRUM Tap/Hld: Play / Drum & BPM Menu",
                                ],
                            ),
                        };
                        lcd_draw_bytes(16, 42, &ttl, AMBER, CARD_BG, 2);
                        for (li, line) in lines.iter().enumerate() {
                            let ly = 68 + (li as u16) * 17;
                            let col = if li < 2 { CYAN } else { WHITE };
                            lcd_draw_bytes(16, ly, line, col, CARD_BG, 1);
                        }
                    }
                    if page_changed {
                        lcd_draw_rect(8, 220, 304, 18, BG);
                        lcd_draw_bytes(16, 224, b"PARA/K1/EDIT:Next Page   BACK:Global", GREEN, BG, 1);
                    }
                }
            }
            UiPage::SavePrompt => {
                if redraw_all {
                    lcd_draw_rect(8, 36, 304, 196, CARD_BG);
                    draw_box_outline(8, 36, 304, 196, 1, CYAN);
                    lcd_draw_bytes(16, 46, b"SAVE / RENAME PRESET", AMBER, CARD_BG, 2);
                    lcd_draw_bytes(176, 78, b"(K2:Slot)", MUTED, CARD_BG, 1);
                    lcd_draw_bytes(16, 156, b"PARA Turn / K3 : Change Character", MUTED, CARD_BG, 1);
                    lcd_draw_bytes(16, 172, b"PARA Push / K1 : Move Cursor", MUTED, CARD_BG, 1);
                    lcd_draw_bytes(16, 188, b"K2             : Target Slot", MUTED, CARD_BG, 1);
                    lcd_draw_bytes(16, 208, b"SAVE:Confirm Save     BACK:Cancel", GREEN, CARD_BG, 1);
                }

                if redraw_all || state.slot != prev.slot {
                    let mut slot_line = *b"SLOT: P001";
                    format_u16_pad(opengp150_core::normalize_preset_slot(state.slot), &mut slot_line[7..10], 3);
                    lcd_draw_bytes(16, 74, &slot_line, CYAN, CARD_BG, 2);
                }

                let cur = (state.save_cursor as usize).min(15);
                let prev_cur = (prev.save_cursor as usize).min(15);
                for i in 0..16usize {
                    let active = i == cur;
                    let was_active = !redraw_all && i == prev_cur;
                    if redraw_all || active != was_active || state.save_name[i] != prev.save_name[i] {
                        let cx = 16 + (i as u16) * 18;
                        let cy = 106u16;
                        let cell_bg = if active { EDIT_BG } else { ROW_SEL_BG };
                        lcd_draw_rect(cx, cy, 17, 30, cell_bg);
                        if active {
                            draw_box_outline(cx, cy, 17, 30, 1, AMBER);
                        }
                        let raw = state.save_name[i];
                        let ch = if (0x20..=0x7E).contains(&raw) { raw } else { b' ' };
                        lcd_draw_bytes(
                            cx + 3,
                            cy + 7,
                            &[ch],
                            if active { AMBER } else { WHITE },
                            cell_bg,
                            2,
                        );
                    }
                }
            }
        }

        PREV_UI = Some(cur_snap);
    }
}

fn fmt_bool_8(v: bool) -> [u8; 8] {
    if v { *b"ON      " } else { *b"OFF     " }
}

fn fmt_i32_8(v: i32) -> [u8; 8] {
    let mut b = [b' '; 8];
    format_i32_right(v, &mut b[..6]);
    b
}

struct HelpLineBuf {
    buf: [u8; 46],
    len: usize,
}

impl HelpLineBuf {
    const fn new() -> Self {
        Self {
            buf: [b' '; 46],
            len: 0,
        }
    }

    fn push_bytes(&mut self, s: &[u8]) {
        for &b in s {
            if self.len >= self.buf.len() {
                break;
            }
            self.buf[self.len] = b;
            self.len += 1;
        }
    }

    fn push_u32(&mut self, mut v: u32) {
        let mut digits = [b'0'; 10];
        let mut n = 0usize;
        loop {
            digits[n] = b'0' + (v % 10) as u8;
            v /= 10;
            n += 1;
            if v == 0 {
                break;
            }
        }
        while n > 0 {
            n -= 1;
            self.push_bytes(&[digits[n]]);
        }
    }

    fn push_channel_from_ver(&mut self, ver: &[u8]) {
        if let Some(pos) = find_subslice(ver, b"-hotfix") {
            self.push_bytes(b"Hotfix");
            let rest = &ver[pos + 7..];
            let digits_start = rest.iter().position(|b| b.is_ascii_digit());
            if let Some(ds) = digits_start {
                self.push_bytes(b" ");
                for &b in &rest[ds..] {
                    if !b.is_ascii_digit() {
                        break;
                    }
                    self.push_bytes(&[b]);
                }
            }
        } else if find_subslice(ver, b"-alpha").is_some() {
            self.push_bytes(b"Alpha");
        } else if find_subslice(ver, b"-beta").is_some() {
            self.push_bytes(b"Beta");
        } else if find_subslice(ver, b"-rc").is_some() {
            self.push_bytes(b"RC");
        } else {
            self.push_bytes(b"Stable");
        }
    }

    fn as_padded(&self) -> &[u8] {
        &self.buf
    }
}

fn find_subslice(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    if needle.is_empty() || haystack.len() < needle.len() {
        return None;
    }
    haystack.windows(needle.len()).position(|w| w.eq_ignore_ascii_case(needle))
}
