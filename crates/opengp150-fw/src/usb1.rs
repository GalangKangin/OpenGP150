// SPDX-License-Identifier: GPL-3.0-only
// OpenGP150-FW — Clean-room i.MX RT106x USB_OTG1 (`0x402E_0000`) & USBPHY1 (`0x400D_9000`) device driver.
// Descriptors (`VID=0x84EF, PID=0x0186` UAC2 + USB-MIDI) extracted verbatim from `dec_20258000.bin`;
// PHY & EHCI controller initialization derived from `FUN_00006f44`, `FUN_00024a60`, `FUN_00025d70`.

use core::cell::UnsafeCell;
use core::sync::atomic::{AtomicBool, AtomicU16, AtomicU32, AtomicU8, Ordering};

use crate::clocks;
use crate::hal::{dsb, mmio_modify32, mmio_read32, mmio_write32, nvic_enable_irq, spin_wait_mask32};
use opengp150_core::uac2::{Uac2InScheduler, mix_playback_pairs, pack_uac2_in_packet, unpack_uac2_out_frames};

pub const USB1_BASE: usize = 0x402E_0000;
pub const USBPHY1_BASE: usize = 0x400D_9000;
const PMU_REG_3P0: usize = 0x400D_8120;
const USB_OTG1_IRQ: u8 = 113;

// EHCI device-mode register offsets relative to USB1_BASE (`0x402E_0000`)
const DCCPARAMS: usize = USB1_BASE + 0x124;
const USBCMD: usize = USB1_BASE + 0x140;
const USBSTS: usize = USB1_BASE + 0x144;
const USBINTR: usize = USB1_BASE + 0x148;
const DEVICEADDR: usize = USB1_BASE + 0x154;
const ENDPOINTLISTADDR: usize = USB1_BASE + 0x158;
const PORTSC1: usize = USB1_BASE + 0x184;
const USBMODE: usize = USB1_BASE + 0x1A8;
const ENDPTSETUPSTAT: usize = USB1_BASE + 0x1AC;
const ENDPTPRIME: usize = USB1_BASE + 0x1B0;
const ENDPTFLUSH: usize = USB1_BASE + 0x1B4;
const ENDPTSTAT: usize = USB1_BASE + 0x1B8;
const ENDPTCOMPLETE: usize = USB1_BASE + 0x1BC;
const ENDPTCTRL0: usize = USB1_BASE + 0x1C0;
const ENDPTCTRL1: usize = USB1_BASE + 0x1C4;
const ENDPTCTRL3: usize = USB1_BASE + 0x1CC;

const USBPHY1_PWD: usize = USBPHY1_BASE + 0x00;
const USBPHY1_CTRL: usize = USBPHY1_BASE + 0x30;
const USBPHY1_CTRL_SET: usize = USBPHY1_BASE + 0x34;
const USBPHY1_CTRL_CLR: usize = USBPHY1_BASE + 0x38;

const DTD_NEXT_TERMINATE: u32 = 1 << 0;
const DTD_ACTIVE: u32 = 1 << 7;
const DTD_MULTO_1: u32 = 1 << 10;
const DTD_IOC: u32 = 1 << 15;

// Verbatim GP-150 descriptors extracted from decompressed OCRAM2 (`0x20258b88..`)
static DEVICE_DESCRIPTOR: [u8; 18] = [
    0x12, 0x01, 0x00, 0x02, 0xEF, 0x02, 0x01, 0x40, 0xEF, 0x84, 0x86, 0x01, 0x01, 0x01, 0x01, 0x02,
    0x03, 0x01,
];

static DEVICE_QUALIFIER_DESCRIPTOR: [u8; 10] = [0x0A, 0x06, 0x00, 0x02, 0xEF, 0x02, 0x01, 0x40, 0x00, 0x00];

static FS_CONFIG_DESCRIPTOR: [u8; 321] = [
    0x09, 0x02, 0x41, 0x01, 0x04, 0x01, 0x04, 0x80, 0x32, 0x08, 0x0B, 0x00, 0x03, 0x01, 0x00, 0x20,
    0x00, 0x09, 0x04, 0x00, 0x00, 0x00, 0x01, 0x01, 0x20, 0x05, 0x09, 0x24, 0x01, 0x00, 0x02, 0x08,
    0x6F, 0x00, 0x00, 0x08, 0x24, 0x0A, 0x11, 0x03, 0x07, 0x00, 0x00, 0x11, 0x24, 0x02, 0x08, 0x01,
    0x02, 0x00, 0x11, 0x02, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x12, 0x24, 0x06, 0x09,
    0x08, 0x0F, 0x00, 0x00, 0x00, 0x0F, 0x00, 0x00, 0x00, 0x0F, 0x00, 0x00, 0x00, 0x00, 0x0C, 0x24,
    0x03, 0x0A, 0x01, 0x01, 0x00, 0x09, 0x11, 0x00, 0x00, 0x00, 0x11, 0x24, 0x02, 0x0B, 0x01, 0x01,
    0x00, 0x11, 0x02, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x12, 0x24, 0x06, 0x0C, 0x0B,
    0x0F, 0x00, 0x00, 0x00, 0x0F, 0x00, 0x00, 0x00, 0x0F, 0x00, 0x00, 0x00, 0x00, 0x0C, 0x24, 0x03,
    0x0D, 0x01, 0x03, 0x00, 0x0C, 0x11, 0x00, 0x00, 0x00, 0x09, 0x04, 0x01, 0x00, 0x00, 0x01, 0x02,
    0x20, 0x00, 0x09, 0x04, 0x01, 0x01, 0x01, 0x01, 0x02, 0x20, 0x00, 0x10, 0x24, 0x01, 0x0A, 0x00,
    0x01, 0x01, 0x00, 0x00, 0x00, 0x02, 0x00, 0x00, 0x00, 0x00, 0x00, 0x06, 0x24, 0x02, 0x01, 0x04,
    0x18, 0x07, 0x05, 0x81, 0x25, 0x00, 0x01, 0x01, 0x08, 0x25, 0x01, 0x00, 0x00, 0x02, 0x00, 0x00,
    0x09, 0x04, 0x02, 0x00, 0x00, 0x01, 0x02, 0x20, 0x00, 0x09, 0x04, 0x02, 0x01, 0x01, 0x01, 0x02,
    0x20, 0x00, 0x10, 0x24, 0x01, 0x0B, 0x00, 0x01, 0x01, 0x00, 0x00, 0x00, 0x02, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x06, 0x24, 0x02, 0x01, 0x04, 0x18, 0x07, 0x05, 0x01, 0x05, 0x00, 0x01, 0x01, 0x08,
    0x25, 0x01, 0x00, 0x00, 0x02, 0x00, 0x00,
    // Interface 3: Class-compliant USB-MIDI 1.0 Streaming (Full-Speed 64 B Bulk EP3 OUT/IN)
    0x09, 0x04, 0x03, 0x00, 0x02, 0x01, 0x03, 0x00, 0x06,
    0x07, 0x24, 0x01, 0x00, 0x01, 0x41, 0x00,
    0x06, 0x24, 0x02, 0x01, 0x01, 0x00,
    0x06, 0x24, 0x02, 0x02, 0x02, 0x00,
    0x09, 0x24, 0x03, 0x01, 0x03, 0x01, 0x02, 0x01, 0x00,
    0x09, 0x24, 0x03, 0x02, 0x04, 0x01, 0x01, 0x01, 0x00,
    0x09, 0x05, 0x03, 0x02, 0x40, 0x00, 0x00, 0x00, 0x00,
    0x05, 0x25, 0x01, 0x01, 0x01,
    0x09, 0x05, 0x83, 0x02, 0x40, 0x00, 0x00, 0x00, 0x00,
    0x05, 0x25, 0x01, 0x01, 0x03,
];

static HS_CONFIG_DESCRIPTOR: [u8; 437] = [
    0x09, 0x02, 0xB5, 0x01, 0x04, 0x01, 0x04, 0x80, 0x32, 0x08, 0x0B, 0x00, 0x03, 0x01, 0x00, 0x20,
    0x00, 0x09, 0x04, 0x00, 0x00, 0x00, 0x01, 0x01, 0x20, 0x05, 0x09, 0x24, 0x01, 0x00, 0x02, 0x08,
    0x7F, 0x00, 0x00, 0x08, 0x24, 0x0A, 0x11, 0x03, 0x07, 0x00, 0x00, 0x11, 0x24, 0x02, 0x08, 0x01,
    0x02, 0x00, 0x11, 0x06, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x22, 0x24, 0x06, 0x09,
    0x08, 0x0F, 0x00, 0x00, 0x00, 0x0F, 0x00, 0x00, 0x00, 0x0F, 0x00, 0x00, 0x00, 0x0F, 0x00, 0x00,
    0x00, 0x0F, 0x00, 0x00, 0x00, 0x0F, 0x00, 0x00, 0x00, 0x0F, 0x00, 0x00, 0x00, 0x00, 0x0C, 0x24,
    0x03, 0x0A, 0x01, 0x01, 0x00, 0x09, 0x11, 0x00, 0x00, 0x00, 0x11, 0x24, 0x02, 0x0B, 0x01, 0x01,
    0x00, 0x11, 0x04, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x1A, 0x24, 0x06, 0x0C, 0x0B,
    0x0F, 0x00, 0x00, 0x00, 0x0F, 0x00, 0x00, 0x00, 0x0F, 0x00, 0x00, 0x00, 0x0F, 0x00, 0x00, 0x00,
    0x0F, 0x00, 0x00, 0x00, 0x00, 0x0C, 0x24, 0x03, 0x0D, 0x01, 0x03, 0x00, 0x0C, 0x11, 0x00, 0x00,
    0x00, 0x09, 0x04, 0x01, 0x00, 0x00, 0x01, 0x02, 0x20, 0x00, 0x09, 0x04, 0x01, 0x01, 0x01, 0x01,
    0x02, 0x20, 0x00, 0x10, 0x24, 0x01, 0x0A, 0x00, 0x01, 0x01, 0x00, 0x00, 0x00, 0x06, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x06, 0x24, 0x02, 0x01, 0x02, 0x10, 0x07, 0x05, 0x81, 0x25, 0x00, 0x01, 0x01,
    0x08, 0x25, 0x01, 0x00, 0x00, 0x02, 0x00, 0x00, 0x09, 0x04, 0x01, 0x02, 0x01, 0x01, 0x02, 0x20,
    0x00, 0x10, 0x24, 0x01, 0x0A, 0x00, 0x01, 0x01, 0x00, 0x00, 0x00, 0x06, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x06, 0x24, 0x02, 0x01, 0x04, 0x18, 0x07, 0x05, 0x81, 0x25, 0x00, 0x01, 0x01, 0x08, 0x25,
    0x01, 0x00, 0x00, 0x02, 0x00, 0x00, 0x09, 0x04, 0x02, 0x00, 0x00, 0x01, 0x02, 0x20, 0x00, 0x09,
    0x04, 0x02, 0x01, 0x01, 0x01, 0x02, 0x20, 0x00, 0x10, 0x24, 0x01, 0x0B, 0x00, 0x01, 0x01, 0x00,
    0x00, 0x00, 0x04, 0x00, 0x00, 0x00, 0x00, 0x00, 0x06, 0x24, 0x02, 0x01, 0x02, 0x10, 0x07, 0x05,
    0x01, 0x05, 0x00, 0x01, 0x01, 0x08, 0x25, 0x01, 0x00, 0x00, 0x02, 0x00, 0x00, 0x09, 0x04, 0x02,
    0x02, 0x01, 0x01, 0x02, 0x20, 0x00, 0x10, 0x24, 0x01, 0x0B, 0x00, 0x01, 0x01, 0x00, 0x00, 0x00,
    0x04, 0x00, 0x00, 0x00, 0x00, 0x00, 0x06, 0x24, 0x02, 0x01, 0x04, 0x18, 0x07, 0x05, 0x01, 0x05,
    0x00, 0x01, 0x01, 0x08, 0x25, 0x01, 0x00, 0x00, 0x02, 0x00, 0x00, 0x09, 0x04, 0x03, 0x00, 0x02,
    0x01, 0x03, 0x00, 0x06, 0x07, 0x24, 0x01, 0x00, 0x01, 0x41, 0x00, 0x06, 0x24, 0x02, 0x01, 0x01,
    0x00, 0x06, 0x24, 0x02, 0x02, 0x02, 0x00, 0x09, 0x24, 0x03, 0x01, 0x03, 0x01, 0x02, 0x01, 0x00,
    0x09, 0x24, 0x03, 0x02, 0x04, 0x01, 0x01, 0x01, 0x00, 0x09, 0x05, 0x03, 0x02, 0x00, 0x02, 0x00,
    0x00, 0x00, 0x05, 0x25, 0x01, 0x01, 0x01, 0x09, 0x05, 0x83, 0x02, 0x00, 0x02, 0x00, 0x00, 0x00,
    0x05, 0x25, 0x01, 0x01, 0x03,
];

const fn utf16_desc<const N: usize>(ascii: &[u8]) -> [u8; N] {
    let mut out = [0u8; N];
    out[0] = N as u8;
    out[1] = 0x03;
    let mut i = 0;
    while i < ascii.len() && (2 + i * 2 + 1) < N {
        out[2 + i * 2] = ascii[i];
        i += 1;
    }
    out
}

static STR_0_LANGID: [u8; 4] = [0x04, 0x03, 0x09, 0x04];
static STR_1_MFR: [u8; 20] = utf16_desc(b"OpenGP150");
static STR_2_PROD: [u8; 14] = utf16_desc(b"GP-150");
static STR_3_SER: [u8; 18] = utf16_desc(b"20241224");
static STR_4_CFG: [u8; 34] = utf16_desc(b"GP-150 HS Config");
static STR_5_AUD: [u8; 26] = utf16_desc(b"GP-150 Audio");
static STR_6_MIDI: [u8; 24] = utf16_desc(b"GP-150 MIDI");

/// EHCI Device Queue Head (`dQH`, 64-byte slot).
#[repr(C, align(64))]
#[derive(Clone, Copy)]
struct QueueHead {
    cap: u32,
    curr_dtd: u32,
    next_dtd: u32,
    token: u32,
    buf_ptr: [u32; 5],
    reserved: u32,
    setup: [u8; 8],
    pad: [u32; 4],
}

impl QueueHead {
    const ZERO: Self = Self {
        cap: 0,
        curr_dtd: 0,
        next_dtd: DTD_NEXT_TERMINATE,
        token: 0,
        buf_ptr: [0; 5],
        reserved: 0,
        setup: [0; 8],
        pad: [0; 4],
    };
}

/// EHCI Device Transfer Descriptor (`dTD`, 32-byte aligned).
#[repr(C, align(32))]
#[derive(Clone, Copy)]
struct Dtd {
    next: u32,
    token: u32,
    buf_ptr: [u32; 5],
    reserved: u32,
}

impl Dtd {
    const ZERO: Self = Self {
        next: DTD_NEXT_TERMINATE,
        token: 0,
        buf_ptr: [0; 5],
        reserved: 0,
    };
}

#[repr(C, align(2048))]
struct EpList([QueueHead; 16]);

struct SyncCell<T>(UnsafeCell<T>);
unsafe impl<T> Sync for SyncCell<T> {}
impl<T> SyncCell<T> {
    const fn new(val: T) -> Self {
        Self(UnsafeCell::new(val))
    }
    #[allow(clippy::mut_from_ref)]
    unsafe fn get_mut(&self) -> &mut T {
        unsafe { &mut *self.0.get() }
    }
}

// EHCI DMA structures MUST live in non-cacheable OCRAM (stock V1.1.1: EP_LIST @ 0x2020_0800,
// dTDs @ 0x2020_0C00). USB_OTG1 bus-master DMA cannot reach DTCM.
#[unsafe(link_section = ".ocram_dma")]
static EP_LIST: SyncCell<EpList> = SyncCell::new(EpList([QueueHead::ZERO; 16]));
#[unsafe(link_section = ".ocram_dma")]
static DTD_EP0_IN: SyncCell<Dtd> = SyncCell::new(Dtd::ZERO);
#[unsafe(link_section = ".ocram_dma")]
static DTD_EP0_OUT: SyncCell<Dtd> = SyncCell::new(Dtd::ZERO);
#[unsafe(link_section = ".ocram_dma")]
static DTD_EP3_OUT: SyncCell<Dtd> = SyncCell::new(Dtd::ZERO);
#[unsafe(link_section = ".ocram_dma")]
static DTD_EP3_IN: SyncCell<Dtd> = SyncCell::new(Dtd::ZERO);

// 512-byte alignment guarantees no buffer straddles a 4 KiB dTD page boundary.
#[repr(align(512))]
struct IoBuf([u8; 512]);
#[unsafe(link_section = ".ocram_dma")]
static EP0_TX_BUF: SyncCell<IoBuf> = SyncCell::new(IoBuf([0; 512]));
#[unsafe(link_section = ".ocram_dma")]
static EP0_RX_BUF: SyncCell<IoBuf> = SyncCell::new(IoBuf([0; 512]));
#[unsafe(link_section = ".ocram_dma")]
static EP3_RX_BUF: SyncCell<IoBuf> = SyncCell::new(IoBuf([0; 512]));
#[unsafe(link_section = ".ocram_dma")]
static EP3_TX_BUF: SyncCell<IoBuf> = SyncCell::new(IoBuf([0; 512]));

const ISO_CHAIN_LEN: usize = 8;
#[repr(C, align(256))]
#[derive(Clone, Copy)]
struct IsoBuf([u8; 256]);
impl IsoBuf {
    const ZERO: Self = Self([0; 256]);
}

#[unsafe(link_section = ".ocram_dma")]
static DTD_EP1_OUT: SyncCell<[Dtd; ISO_CHAIN_LEN]> = SyncCell::new([Dtd::ZERO; ISO_CHAIN_LEN]);
#[unsafe(link_section = ".ocram_dma")]
static DTD_EP1_IN: SyncCell<[Dtd; ISO_CHAIN_LEN]> = SyncCell::new([Dtd::ZERO; ISO_CHAIN_LEN]);
#[unsafe(link_section = ".ocram_dma")]
static EP1_OUT_BUFS: SyncCell<[IsoBuf; ISO_CHAIN_LEN]> =
    SyncCell::new([IsoBuf::ZERO; ISO_CHAIN_LEN]);
#[unsafe(link_section = ".ocram_dma")]
static EP1_IN_BUFS: SyncCell<[IsoBuf; ISO_CHAIN_LEN]> =
    SyncCell::new([IsoBuf::ZERO; ISO_CHAIN_LEN]);

const UAC2_AUDIO_RING_FRAMES: usize = 512;
const UAC2_AUDIO_RING_MASK: usize = UAC2_AUDIO_RING_FRAMES - 1;
#[unsafe(link_section = ".sdram_bss")]
static USB_OUT_RING: SyncCell<[[f32; 4]; UAC2_AUDIO_RING_FRAMES]> =
    SyncCell::new([[0.0; 4]; UAC2_AUDIO_RING_FRAMES]);
static USB_OUT_HEAD: AtomicU16 = AtomicU16::new(0);
static USB_OUT_TAIL: AtomicU16 = AtomicU16::new(0);

#[unsafe(link_section = ".sdram_bss")]
static USB_IN_RING: SyncCell<[[f32; 6]; UAC2_AUDIO_RING_FRAMES]> =
    SyncCell::new([[0.0; 6]; UAC2_AUDIO_RING_FRAMES]);
static USB_IN_HEAD: AtomicU16 = AtomicU16::new(0);
static USB_IN_TAIL: AtomicU16 = AtomicU16::new(0);

static UAC2_IN_SCHED: SyncCell<Uac2InScheduler> = SyncCell::new(Uac2InScheduler::new());
static EP1_IN_ALT: AtomicU8 = AtomicU8::new(0);
static EP1_OUT_ALT: AtomicU8 = AtomicU8::new(0);
static EP1_IN_HEAD_IDX: AtomicU8 = AtomicU8::new(0);
static EP1_OUT_HEAD_IDX: AtomicU8 = AtomicU8::new(0);
static UAC2_SAMPLE_RATE: AtomicU32 = AtomicU32::new(48_000);
static UAC2_IN_PKTS: AtomicU32 = AtomicU32::new(0);
static UAC2_OUT_PKTS: AtomicU32 = AtomicU32::new(0);
static USB_OUT_PRIMED: AtomicBool = AtomicBool::new(false);
static USB_OUT_DROPPED_FRAMES: AtomicU32 = AtomicU32::new(0);
static USB_LOOP_UNDERRUNS: AtomicU32 = AtomicU32::new(0);
static USB_AUDIO_EPOCH: AtomicU32 = AtomicU32::new(0);
static EP0_PENDING_OUT_ENTITY: AtomicU8 = AtomicU8::new(0);
static EP0_PENDING_OUT_CS: AtomicU8 = AtomicU8::new(0);
static EP0_PENDING_OUT_LEN: AtomicU16 = AtomicU16::new(0);
static FU09_MUTE: AtomicU8 = AtomicU8::new(0);
static FU0C_MUTE: AtomicU8 = AtomicU8::new(0);
static FU09_VOL: AtomicU16 = AtomicU16::new(0);
static FU0C_VOL: AtomicU16 = AtomicU16::new(0);

const MIDI_RX_RING_LEN: usize = 16384;
const MIDI_TX_RING_LEN: usize = 16384;
#[unsafe(link_section = ".sdram_bss")]
static MIDI_RX_RING: SyncCell<[u8; MIDI_RX_RING_LEN]> = SyncCell::new([0; MIDI_RX_RING_LEN]);
static MIDI_RX_HEAD: AtomicU16 = AtomicU16::new(0);
static MIDI_RX_TAIL: AtomicU16 = AtomicU16::new(0);
#[unsafe(link_section = ".sdram_bss")]
static MIDI_TX_RING: SyncCell<[u8; MIDI_TX_RING_LEN]> = SyncCell::new([0; MIDI_TX_RING_LEN]);
static MIDI_TX_HEAD: AtomicU16 = AtomicU16::new(0);
static MIDI_TX_TAIL: AtomicU16 = AtomicU16::new(0);
static CONFIGURED: AtomicBool = AtomicBool::new(false);
static REBOOT_REQUESTED: AtomicBool = AtomicBool::new(false);
static PENDING_ADDR: AtomicU8 = AtomicU8::new(0);

#[inline]
pub fn is_configured() -> bool {
    CONFIGURED.load(Ordering::Acquire)
}

#[inline]
pub fn bootloader_reboot_requested() -> bool {
    REBOOT_REQUESTED.load(Ordering::Acquire)
}

#[inline]
pub fn request_bootloader_reboot() {
    REBOOT_REQUESTED.store(true, Ordering::Release);
}

/// Drops the USB1 High-Speed D+ pull-up (`USBCMD[RS] = 0`) so the host cleanly sees disconnect
/// before `SYSRESETREQ` hands control back to the stock GP-150 bootloader.
pub unsafe fn detach_bus() {
    CONFIGURED.store(false, Ordering::Release);
    unsafe {
        mmio_write32(USBINTR, 0);
        mmio_modify32(USBCMD, |v| v & !1);
        dsb();
    }
}

/// Initializes USB1 3P0 regulator, UTMI PHY (`0x400D_9000`), EHCI device controller (`0x402E_0000`) & NVIC IRQ 113.
pub unsafe fn init() {
    unsafe {
        clocks::enable_usb1_phy_clock();

        // Enable USB 3.0V internal regulator (`PMU_REG_3P0` = 0x400D_8120 per `FUN_00006f44`).
        mmio_modify32(PMU_REG_3P0, |v| (v & !0x1F00) | 0x1701);

        // Stop any active Run/Stop state before resetting USB_OTG1 controller (`USBCMD[RST]`) & check DCCPARAMS DEN >= 4 (`FUN_00024a60`).
        mmio_write32(USBINTR, 0);
        mmio_modify32(USBCMD, |v| v & !1);
        dsb();
        mmio_modify32(USBCMD, |v| v | (1 << 1));
        spin_wait_mask32(USBCMD, 1 << 1, false, 200_000);
        if (mmio_read32(DCCPARAMS) & 0x1F) < 4 {
            return;
        }

        // Initialize USBPHY1 UTMI power & clocks (`0x400D_9000`, `FUN_00025d70`).
        mmio_write32(USBPHY1_CTRL_SET, 1 << 31); // SFTRST pulse to clear warm bootloader state
        dsb();
        for _ in 0..64 {
            core::hint::spin_loop();
        }
        mmio_write32(USBPHY1_CTRL_CLR, (1 << 31) | (1 << 30)); // Clear SFTRST & CLKGATE
        dsb();
        mmio_write32(USBPHY1_PWD, 0);
        mmio_write32(USBPHY1_CTRL_SET, (1 << 14) | (1 << 15)); // ENUTMILEVEL2 | ENUTMILEVEL3
        let _ = USBPHY1_CTRL;
        // Disable USB charger detection on D+/D- (stock V1.1.1 @0x25e14: EN_B | CHK_CHRG_B).
        mmio_write32(0x400D_81B4, 0x0018_0000);

        // Device mode (`CM = 0b10`) + TripWire/SLOM (`FUN_00024a60`).
        mmio_modify32(USBMODE, |v| (v & !0x3) | 0x2);

        let ep_list = EP_LIST.get_mut();
        ep_list.0 = [QueueHead::ZERO; 16];
        // EP0 OUT (index 0) and EP0 IN (index 1): max packet = 64, IOS = 1 on EP0 OUT
        ep_list.0[0].cap = (64 << 16) | (1 << 15);
        ep_list.0[1].cap = 64 << 16;

        dsb();
        mmio_write32(ENDPOINTLISTADDR, (ep_list as *const EpList) as u32);
        mmio_write32(USBSTS, 0xFFFF_FFFF);
        // Enable UI | UEI | PCI | URI | SLI interrupts
        mmio_write32(USBINTR, (1 << 0) | (1 << 1) | (1 << 2) | (1 << 6) | (1 << 8));
        // Priority 0 (highest under PRIGROUP=3) so 125 us High-Speed UAC2 ISO microframes always
        // preempt 1.33 ms SAI1 audio DSP blocks cleanly without dropping ISO packets.
        nvic_enable_irq(USB_OTG1_IRQ, 0, 0);

        // Clear USBCMD[ITC] (bits 23:16 = 0 -> immediate IRQ per 125 us uframe instead of 1.0 ms reset default)
        // and set Run/Stop (`USBCMD[RS]`) to pull D+ high!
        mmio_modify32(USBCMD, |v| (v & !(0xFF << 16)) | 1);
    }
}

unsafe fn prime_ep(ep_slot: usize, dtd: &mut Dtd, buf_addr: u32, len: usize) {
    let ep_list = unsafe { EP_LIST.get_mut() };
    let bit = if (ep_slot & 1) == 0 {
        1u32 << (ep_slot >> 1)
    } else {
        1u32 << (16 + (ep_slot >> 1))
    };

    dtd.next = DTD_NEXT_TERMINATE;
    dtd.token = ((len as u32) << 16) | DTD_IOC | DTD_ACTIVE;
    dtd.buf_ptr[0] = buf_addr;
    dtd.buf_ptr[1] = (buf_addr & !0xFFF).wrapping_add(0x1000);
    dtd.buf_ptr[2] = 0;
    dtd.buf_ptr[3] = 0;
    dtd.buf_ptr[4] = 0;

    let qh = &mut ep_list.0[ep_slot];
    qh.next_dtd = (dtd as *const Dtd) as u32;
    qh.token = 0;
    unsafe { dsb() };
    unsafe { mmio_write32(ENDPTPRIME, bit) };
}

unsafe fn ep0_send(data: &[u8], w_length: u16) {
    let n = data.len().min(w_length as usize).min(512);
    let buf = unsafe { EP0_TX_BUF.get_mut() };
    buf.0[..n].copy_from_slice(&data[..n]);
    let dtd_in = unsafe { DTD_EP0_IN.get_mut() };
    let dtd_out = unsafe { DTD_EP0_OUT.get_mut() };
    let rx_buf = unsafe { EP0_RX_BUF.get_mut() };
    unsafe {
        prime_ep(1, dtd_in, buf.0.as_ptr() as u32, n);
        prime_ep(0, dtd_out, rx_buf.0.as_ptr() as u32, 0); // Status OUT ZLP
    }
}

unsafe fn ep0_zlp_ack() {
    let dtd_in = unsafe { DTD_EP0_IN.get_mut() };
    unsafe { prime_ep(1, dtd_in, 0, 0) };
}

unsafe fn configure_midi_endpoints() {
    let high_speed = unsafe { ((mmio_read32(PORTSC1) >> 9) & 1) != 0 };
    let mps: u32 = if high_speed { 512 } else { 64 };
    let ep_list = unsafe { EP_LIST.get_mut() };
    // EP1 OUT = slot 2 (ISO), EP1 IN = slot 3 (ISO): Mult=1 (bits 31:30 = 01), ZLT=1 (bit 29), MPS=256
    ep_list.0[2].cap = (1 << 30) | (1 << 29) | (256 << 16);
    ep_list.0[3].cap = (1 << 30) | (1 << 29) | (256 << 16);
    // EP3 OUT = slot 6, EP3 IN = slot 7
    ep_list.0[6].cap = (mps << 16) | (1 << 29); // ZLT = 1
    ep_list.0[7].cap = (mps << 16) | (1 << 29);

    EP1_IN_ALT.store(0, Ordering::Release);
    EP1_OUT_ALT.store(0, Ordering::Release);
    unsafe {
        // Ensure EP1 ISO channels start disabled until host sends SET_INTERFACE(alt > 0)
        mmio_write32(ENDPTCTRL1, (1 << 2) | (1 << 18));
        // Bulk (type 2), enable OUT (RXE|RXR|RXT=2) & IN (TXE|TXR|TXT=2)
        mmio_write32(ENDPTCTRL3, (2 << 2) | (1 << 6) | (1 << 7) | (2 << 18) | (1 << 22) | (1 << 23));
        let rx_buf = EP3_RX_BUF.get_mut();
        let dtd = DTD_EP3_OUT.get_mut();
        prime_ep(6, dtd, rx_buf.0.as_ptr() as u32, mps as usize);
    }
    CONFIGURED.store(true, Ordering::Release);
}

#[inline]
fn uac2_in_ring_avail() -> usize {
    let head = USB_IN_HEAD.load(Ordering::Acquire) as usize;
    let tail = USB_IN_TAIL.load(Ordering::Relaxed) as usize;
    (head + UAC2_AUDIO_RING_FRAMES - tail) & UAC2_AUDIO_RING_MASK
}

unsafe fn prepare_ep1_in_dtd(idx: usize) {
    let high_speed = unsafe { ((mmio_read32(PORTSC1) >> 9) & 1) != 0 };
    let alt = EP1_IN_ALT.load(Ordering::Acquire);
    let (channels, bits): (usize, u8) = if high_speed {
        if alt == 1 { (6, 16) } else { (6, 24) }
    } else {
        (2, 24)
    };
    let frame_bytes = channels * if bits <= 16 { 2 } else { 4 };
    let max_frames = (256 / frame_bytes).min(49);
    let avail = uac2_in_ring_avail();
    let sr = UAC2_SAMPLE_RATE.load(Ordering::Relaxed);
    let count = unsafe {
        UAC2_IN_SCHED
            .get_mut()
            .next_frame_count(high_speed, sr, avail, max_frames)
    };

    let mut temp_frames = [[0.0f32; 6]; 50];
    let ring = unsafe { USB_IN_RING.get_mut() };
    let mut tail = USB_IN_TAIL.load(Ordering::Relaxed) as usize;
    let head = USB_IN_HEAD.load(Ordering::Acquire) as usize;
    for dst in temp_frames.iter_mut().take(count) {
        if tail != head {
            *dst = ring[tail];
            tail = (tail + 1) & UAC2_AUDIO_RING_MASK;
        }
    }
    USB_IN_TAIL.store(tail as u16, Ordering::Release);

    let bufs = unsafe { EP1_IN_BUFS.get_mut() };
    let pkt_bytes = pack_uac2_in_packet(&temp_frames[..count], count, channels, bits, &mut bufs[idx].0);
    let buf_addr = bufs[idx].0.as_ptr() as u32;
    let dtds = unsafe { DTD_EP1_IN.get_mut() };
    let dtd = &mut dtds[idx];
    dtd.next = DTD_NEXT_TERMINATE;
    dtd.token = ((pkt_bytes as u32) << 16) | DTD_IOC | DTD_MULTO_1 | DTD_ACTIVE;
    dtd.buf_ptr[0] = buf_addr;
    dtd.buf_ptr[1] = (buf_addr & !0xFFF).wrapping_add(0x1000);
    dtd.buf_ptr[2] = 0;
    dtd.buf_ptr[3] = 0;
    dtd.buf_ptr[4] = 0;
}

unsafe fn prepare_ep1_out_dtd(idx: usize) {
    let bufs = unsafe { EP1_OUT_BUFS.get_mut() };
    let buf_addr = bufs[idx].0.as_ptr() as u32;
    let dtds = unsafe { DTD_EP1_OUT.get_mut() };
    let dtd = &mut dtds[idx];
    dtd.next = DTD_NEXT_TERMINATE;
    dtd.token = (256u32 << 16) | DTD_IOC | DTD_ACTIVE;
    dtd.buf_ptr[0] = buf_addr;
    dtd.buf_ptr[1] = (buf_addr & !0xFFF).wrapping_add(0x1000);
    dtd.buf_ptr[2] = 0;
    dtd.buf_ptr[3] = 0;
    dtd.buf_ptr[4] = 0;
}

unsafe fn configure_ep1_in(alt: u8) {
    USB_AUDIO_EPOCH.fetch_add(1, Ordering::Relaxed);
    const EP1_IN_BIT: u32 = 1 << 17;
    unsafe {
        mmio_write32(ENDPTFLUSH, EP1_IN_BIT);
        spin_wait_mask32(ENDPTFLUSH, EP1_IN_BIT, false, 20_000);
        mmio_write32(ENDPTCOMPLETE, EP1_IN_BIT);
    }
    EP1_IN_ALT.store(alt, Ordering::Release);
    if alt == 0 {
        USB_IN_HEAD.store(0, Ordering::Release);
        USB_IN_TAIL.store(0, Ordering::Release);
        unsafe {
            mmio_modify32(ENDPTCTRL1, |v| (v & 0x0000_FFFF) | (1 << 18));
        }
        return;
    }

    unsafe {
        // Pre-center capture FIFO in Uac2InScheduler's [48..192] hysteresis window (128 silent frames).
        USB_IN_TAIL.store(0, Ordering::Release);
        USB_IN_RING.get_mut()[..128].fill([0.0; 6]);
        USB_IN_HEAD.store(128, Ordering::Release);
        UAC2_IN_SCHED.get_mut().reset();
        let ep_list = EP_LIST.get_mut();
        ep_list.0[3].cap = (1 << 30) | (1 << 29) | (256 << 16);
        mmio_modify32(ENDPTCTRL1, |v| {
            (v & 0x0000_FFFF) | (1 << 18) | (1 << 22) | (1 << 23)
        });

        for i in 0..ISO_CHAIN_LEN {
            prepare_ep1_in_dtd(i);
        }
        let dtds = DTD_EP1_IN.get_mut();
        for i in 0..(ISO_CHAIN_LEN - 1) {
            dtds[i].next = (&dtds[i + 1] as *const Dtd) as u32;
        }
        dtds[ISO_CHAIN_LEN - 1].next = DTD_NEXT_TERMINATE;
        EP1_IN_HEAD_IDX.store(0, Ordering::Release);

        ep_list.0[3].next_dtd = (&dtds[0] as *const Dtd) as u32;
        ep_list.0[3].token = 0;
        dsb();
        mmio_write32(ENDPTPRIME, EP1_IN_BIT);
    }
}

unsafe fn configure_ep1_out(alt: u8) {
    USB_AUDIO_EPOCH.fetch_add(1, Ordering::Relaxed);
    const EP1_OUT_BIT: u32 = 1 << 1;
    unsafe {
        mmio_write32(ENDPTFLUSH, EP1_OUT_BIT);
        spin_wait_mask32(ENDPTFLUSH, EP1_OUT_BIT, false, 20_000);
        mmio_write32(ENDPTCOMPLETE, EP1_OUT_BIT);
    }
    EP1_OUT_ALT.store(alt, Ordering::Release);
    USB_OUT_HEAD.store(0, Ordering::Release);
    USB_OUT_TAIL.store(0, Ordering::Release);
    USB_OUT_PRIMED.store(false, Ordering::Release);
    if alt == 0 {
        unsafe {
            mmio_modify32(ENDPTCTRL1, |v| (v & 0xFFFF_0000) | (1 << 2));
        }
        return;
    }

    unsafe {
        let ep_list = EP_LIST.get_mut();
        ep_list.0[2].cap = (1 << 30) | (1 << 29) | (256 << 16);
        mmio_modify32(ENDPTCTRL1, |v| {
            (v & 0xFFFF_0000) | (1 << 2) | (1 << 6) | (1 << 7)
        });

        for i in 0..ISO_CHAIN_LEN {
            prepare_ep1_out_dtd(i);
        }
        let dtds = DTD_EP1_OUT.get_mut();
        for i in 0..(ISO_CHAIN_LEN - 1) {
            dtds[i].next = (&dtds[i + 1] as *const Dtd) as u32;
        }
        dtds[ISO_CHAIN_LEN - 1].next = DTD_NEXT_TERMINATE;
        EP1_OUT_HEAD_IDX.store(0, Ordering::Release);

        ep_list.0[2].next_dtd = (&dtds[0] as *const Dtd) as u32;
        ep_list.0[2].token = 0;
        dsb();
        mmio_write32(ENDPTPRIME, EP1_OUT_BIT);
    }
}

/// Uses NXP i.MX RT106x EHCI `USBCMD[ATDTW]` (`bit 14`) tripwire when re-priming a live ISO dTD ring
/// so a dTD can never stay orphaned as `DTD_ACTIVE` while the endpoint is halted/unprimed.
unsafe fn ensure_iso_ep_primed(ep_slot: usize, ep_bit: u32, dtd_head_addr: u32, all_retired: bool) {
    unsafe {
        dsb();
        let need_prime = if all_retired {
            true
        } else if (mmio_read32(ENDPTPRIME) & ep_bit) != 0 {
            false
        } else {
            let mut stat: u32;
            loop {
                mmio_modify32(USBCMD, |c| c | (1 << 14)); // ATDTW
                stat = mmio_read32(ENDPTSTAT);
                if (mmio_read32(USBCMD) & (1 << 14)) != 0 {
                    mmio_modify32(USBCMD, |c| c & !(1 << 14));
                    break;
                }
            }
            (stat & ep_bit) == 0
        };
        if need_prime {
            let ep_list = EP_LIST.get_mut();
            ep_list.0[ep_slot].next_dtd = dtd_head_addr;
            ep_list.0[ep_slot].token = 0;
            dsb();
            mmio_write32(ENDPTPRIME, ep_bit);
        }
    }
}

unsafe fn process_ep1_in_complete() {
    if EP1_IN_ALT.load(Ordering::Acquire) == 0 {
        return;
    }
    const EP1_IN_BIT: u32 = 1 << 17;
    let dtds = unsafe { DTD_EP1_IN.get_mut() };
    let mut head = (EP1_IN_HEAD_IDX.load(Ordering::Relaxed) as usize) & (ISO_CHAIN_LEN - 1);
    let mut retired = 0usize;

    while retired < ISO_CHAIN_LEN && (dtds[head].token & DTD_ACTIVE) == 0 {
        UAC2_IN_PKTS.fetch_add(1, Ordering::Relaxed);
        unsafe { prepare_ep1_in_dtd(head) };
        let prev_tail = (head + ISO_CHAIN_LEN - 1) & (ISO_CHAIN_LEN - 1);
        dtds[prev_tail].next = (&dtds[head] as *const Dtd) as u32;
        head = (head + 1) & (ISO_CHAIN_LEN - 1);
        retired += 1;
    }
    EP1_IN_HEAD_IDX.store(head as u8, Ordering::Release);

    unsafe {
        ensure_iso_ep_primed(
            3,
            EP1_IN_BIT,
            (&dtds[head] as *const Dtd) as u32,
            retired == ISO_CHAIN_LEN,
        );
    }
}

unsafe fn process_ep1_out_complete() {
    let alt = EP1_OUT_ALT.load(Ordering::Acquire);
    if alt == 0 {
        return;
    }
    const EP1_OUT_BIT: u32 = 1 << 1;
    let high_speed = unsafe { ((mmio_read32(PORTSC1) >> 9) & 1) != 0 };
    let (channels, bits): (usize, u8) = if high_speed {
        if alt == 1 { (4, 16) } else { (4, 24) }
    } else {
        (2, 24)
    };

    let dtds = unsafe { DTD_EP1_OUT.get_mut() };
    let bufs = unsafe { EP1_OUT_BUFS.get_mut() };
    let ring = unsafe { USB_OUT_RING.get_mut() };
    let mut head_idx = (EP1_OUT_HEAD_IDX.load(Ordering::Relaxed) as usize) & (ISO_CHAIN_LEN - 1);
    let mut retired = 0usize;
    let mut frames = [[0.0f32; 4]; 32];

    while retired < ISO_CHAIN_LEN && (dtds[head_idx].token & DTD_ACTIVE) == 0 {
        let token = dtds[head_idx].token;
        let rem = ((token >> 16) & 0x7FFF) as usize;
        let rx_len = 256usize.saturating_sub(rem);
        // Bit 6 = Halted, Bit 5 = Data Buffer Error, Bit 3 = Transaction Error (0x68).
        if (token & 0x68) == 0 && rx_len > 0 {
            UAC2_OUT_PKTS.fetch_add(1, Ordering::Relaxed);
            let n = unpack_uac2_out_frames(&bufs[head_idx].0[..rx_len], channels, bits, &mut frames);
            let mut w_head = USB_OUT_HEAD.load(Ordering::Relaxed) as usize;
            let r_tail = USB_OUT_TAIL.load(Ordering::Acquire) as usize;
            for frame in &frames[..n] {
                let next = (w_head + 1) & UAC2_AUDIO_RING_MASK;
                if next != r_tail {
                    ring[w_head] = *frame;
                    w_head = next;
                } else {
                    USB_OUT_DROPPED_FRAMES.fetch_add(1, Ordering::Relaxed);
                }
            }
            USB_OUT_HEAD.store(w_head as u16, Ordering::Release);
        }

        unsafe { prepare_ep1_out_dtd(head_idx) };
        let prev_tail = (head_idx + ISO_CHAIN_LEN - 1) & (ISO_CHAIN_LEN - 1);
        dtds[prev_tail].next = (&dtds[head_idx] as *const Dtd) as u32;
        head_idx = (head_idx + 1) & (ISO_CHAIN_LEN - 1);
        retired += 1;
    }
    EP1_OUT_HEAD_IDX.store(head_idx as u8, Ordering::Release);

    unsafe {
        ensure_iso_ep_primed(
            2,
            EP1_OUT_BIT,
            (&dtds[head_idx] as *const Dtd) as u32,
            retired == ISO_CHAIN_LEN,
        );
    }
}

/// Pops up to `left.len()` stereo USB playback samples (`EP1 OUT`) into `left` and `right`.
#[inline(always)]
fn uac2_vol_q8_to_gain(vol_raw: u16) -> f32 {
    let db = (vol_raw as i16) as f32 * (1.0 / 256.0);
    if db <= -48.0 {
        return 0.0;
    }
    if db >= 0.0 {
        return 1.0;
    }
    let x = (db * 0.166_096_4).clamp(-24.0, 0.0);
    let i = if x >= 0.0 { x as i32 } else { (x as i32) - 1 };
    let f = x - i as f32;
    let p = 1.0
        + f * (core::f32::consts::LN_2
            + f * (0.240_226_5 + f * (0.055_504_1 + f * (0.009_618_1 + f * 0.001_333_35))));
    let bits = ((i + 127).clamp(1, 254) as u32) << 23;
    (f32::from_bits(bits) * p).clamp(0.0, 1.0)
}

/// Returns `true` when the USB host has enabled UAC2 capture streaming (`EP1 IN`).
#[inline]
pub fn uac2_in_active() -> bool {
    EP1_IN_ALT.load(Ordering::Acquire) != 0
}

/// Returns `true` when the USB host has enabled UAC2 playback streaming (`EP1 OUT`).
#[inline]
pub fn uac2_out_active() -> bool {
    EP1_OUT_ALT.load(Ordering::Acquire) != 0
}

/// Waits for `64` frames (1.33 ms) initial prefill to absorb USB microframe jitter without dropouts.
#[unsafe(link_section = ".text.itcm_irq")]
pub fn uac2_pop_playback(left: &mut [f32], right: &mut [f32]) -> usize {
    pop_playback(left, right, false)
}

pub fn uac2_pop_loop_return(left: &mut [f32], right: &mut [f32]) -> bool {
    let n = left.len().min(right.len());
    n != 0 && pop_playback(left, right, true) == n
}

pub fn uac2_loop_format_supported() -> bool {
    (unsafe { ((mmio_read32(PORTSC1) >> 9) & 1) != 0 })
        && UAC2_SAMPLE_RATE.load(Ordering::Relaxed) == 48_000
}

pub fn uac2_audio_epoch() -> u32 {
    USB_AUDIO_EPOCH.load(Ordering::Relaxed)
}

pub fn uac2_stream_open() -> bool {
    EP1_IN_ALT.load(Ordering::Acquire) != 0 || EP1_OUT_ALT.load(Ordering::Acquire) != 0
}

/// Discard software-queued audio from the previous routing mode.
pub fn uac2_reset_loop_queues() {
    with_usb_irq_masked(|| {
        USB_OUT_TAIL.store(USB_OUT_HEAD.load(Ordering::Acquire), Ordering::Release);
        USB_IN_HEAD.store(USB_IN_TAIL.load(Ordering::Acquire), Ordering::Release);
        USB_OUT_PRIMED.store(false, Ordering::Relaxed);
    });
}

#[unsafe(link_section = ".text.itcm_irq")]
fn pop_playback(left: &mut [f32], right: &mut [f32], loop_return: bool) -> usize {
    let n = left.len().min(right.len());
    if EP1_OUT_ALT.load(Ordering::Acquire) == 0 {
        left[..n].fill(0.0);
        right[..n].fill(0.0);
        return 0;
    }
    with_usb_irq_masked(|| {
        if EP1_OUT_ALT.load(Ordering::Acquire) == 0
            || (loop_return && (!uac2_loop_format_supported() || EP1_IN_ALT.load(Ordering::Acquire) == 0))
        {
            left[..n].fill(0.0);
            right[..n].fill(0.0);
            return 0;
        }
        let ring = unsafe { USB_OUT_RING.get_mut() };
        let mut tail = USB_OUT_TAIL.load(Ordering::Relaxed) as usize;
        let head = USB_OUT_HEAD.load(Ordering::Acquire) as usize;
        let avail = (head + UAC2_AUDIO_RING_FRAMES - tail) & UAC2_AUDIO_RING_MASK;
        if loop_return && avail < n {
            if USB_OUT_PRIMED.swap(false, Ordering::Relaxed) {
                USB_LOOP_UNDERRUNS.fetch_add(1, Ordering::Relaxed);
                USB_OUT_TAIL.store(head as u16, Ordering::Release);
            }
            left[..n].fill(0.0);
            right[..n].fill(0.0);
            return 0;
        }
        if !USB_OUT_PRIMED.load(Ordering::Relaxed) {
            if avail < 64 {
                left[..n].fill(0.0);
                right[..n].fill(0.0);
                return 0;
            }
            USB_OUT_PRIMED.store(true, Ordering::Relaxed);
        }
        // Re-center ring to 192 frames (4.0 ms) if clock drift builds excessive latency (> 384 frames).
        if avail > 384 {
            tail = (tail + (avail - 192)) & UAC2_AUDIO_RING_MASK;
            USB_OUT_DROPPED_FRAMES.fetch_add((avail - 192) as u32, Ordering::Relaxed);
        }
        let mut popped = 0usize;
        for i in 0..n {
            if tail != head {
                let frame = ring[tail];
                let [l, r] = if loop_return { [frame[0], frame[1]] } else { mix_playback_pairs(frame) };
                left[i] = l;
                right[i] = r;
                tail = (tail + 1) & UAC2_AUDIO_RING_MASK;
                popped += 1;
            } else {
                left[i] = 0.0;
                right[i] = 0.0;
            }
        }
        USB_OUT_TAIL.store(tail as u16, Ordering::Release);
        if popped == 0 {
            USB_OUT_PRIMED.store(false, Ordering::Relaxed);
        } else if FU0C_MUTE.load(Ordering::Relaxed) != 0 {
            left[..n].fill(0.0);
            right[..n].fill(0.0);
        } else {
            let pb_gain = uac2_vol_q8_to_gain(FU0C_VOL.load(Ordering::Relaxed));
            if (pb_gain - 1.0).abs() > 1e-4 {
                for s in &mut left[..n] {
                    *s *= pb_gain;
                }
                for s in &mut right[..n] {
                    *s *= pb_gain;
                }
            }
        }
        popped
    })
}

/// Pushes a 64-sample block of 6-channel USB capture audio (`EP1 IN`: Ch 1/2 Main, Ch 3/4 Dry DI, Ch 5/6 Loopback).
#[unsafe(link_section = ".text.itcm_irq")]
pub fn uac2_push_capture(
    ch0_l: &[f32],
    ch1_r: &[f32],
    ch2_dry_l: &[f32],
    ch3_dry_r: &[f32],
    ch4_loop_l: &[f32],
    ch5_loop_r: &[f32],
    gain: f32,
) {
    push_capture(ch0_l, ch1_r, ch2_dry_l, ch3_dry_r, ch4_loop_l, ch5_loop_r, gain, gain);
}

pub fn uac2_push_loop_capture(
    send: &[[f32; opengp150_core::AUDIO_BLOCK_SAMPLES]; 2],
    record: [&[f32]; 4],
    record_gain: f32,
) {
    let [dry_l, dry_r, wet_l, wet_r] = record;
    push_capture(&send[0], &send[1], dry_l, dry_r, wet_l, wet_r, 1.0, record_gain);
}

#[unsafe(link_section = ".text.itcm_irq")]
fn push_capture(
    ch0_l: &[f32],
    ch1_r: &[f32],
    ch2_dry_l: &[f32],
    ch3_dry_r: &[f32],
    ch4_loop_l: &[f32],
    ch5_loop_r: &[f32],
    main_gain: f32,
    record_gain: f32,
) {
    if EP1_IN_ALT.load(Ordering::Acquire) == 0 {
        return;
    }
    let n = ch0_l
        .len()
        .min(ch1_r.len())
        .min(ch2_dry_l.len())
        .min(ch3_dry_r.len())
        .min(ch4_loop_l.len())
        .min(ch5_loop_r.len());
    let class_gain = if FU09_MUTE.load(Ordering::Relaxed) != 0 {
        0.0
    } else {
        uac2_vol_q8_to_gain(FU09_VOL.load(Ordering::Relaxed))
    };
    let main_gain = main_gain * class_gain;
    let eff_gain = record_gain * class_gain;
    with_usb_irq_masked(|| {
        if EP1_IN_ALT.load(Ordering::Acquire) == 0 {
            return;
        }
        let ring = unsafe { USB_IN_RING.get_mut() };
        let mut head = USB_IN_HEAD.load(Ordering::Relaxed) as usize;
        let mut tail = USB_IN_TAIL.load(Ordering::Acquire) as usize;
        let avail = (head + UAC2_AUDIO_RING_FRAMES - tail) & UAC2_AUDIO_RING_MASK;
        if avail + n >= UAC2_AUDIO_RING_FRAMES - 16 {
            tail = (tail + n) & UAC2_AUDIO_RING_MASK;
            USB_IN_TAIL.store(tail as u16, Ordering::Release);
        }
        for i in 0..n {
            ring[head] = [
                ch0_l[i] * main_gain,
                ch1_r[i] * main_gain,
                ch2_dry_l[i] * eff_gain,
                ch3_dry_r[i] * eff_gain,
                ch4_loop_l[i] * eff_gain,
                ch5_loop_r[i] * eff_gain,
            ];
            head = (head + 1) & UAC2_AUDIO_RING_MASK;
        }
        USB_IN_HEAD.store(head as u16, Ordering::Release);
    });
}

/// Returns `(in_alt, out_alt, in_pkts, out_pkts)` for live UAC2 diagnostics.
pub fn uac2_diag() -> (u8, u8, u32, u32) {
    (
        EP1_IN_ALT.load(Ordering::Acquire),
        EP1_OUT_ALT.load(Ordering::Acquire),
        UAC2_IN_PKTS.load(Ordering::Relaxed),
        UAC2_OUT_PKTS.load(Ordering::Relaxed),
    )
}

pub fn uac2_loop_diag() -> (u32, u32) {
    (USB_LOOP_UNDERRUNS.load(Ordering::Relaxed), USB_OUT_DROPPED_FRAMES.load(Ordering::Relaxed))
}

unsafe fn handle_setup_packet() {
    // EHCI TripWire read of 8-byte SETUP buffer
    let mut setup: [u8; 8];
    unsafe {
        loop {
            mmio_modify32(USBCMD, |c| c | (1 << 13)); // SUTW
            setup = EP_LIST.get_mut().0[0].setup;
            if (mmio_read32(USBCMD) & (1 << 13)) != 0 {
                mmio_modify32(USBCMD, |c| c & !(1 << 13));
                break;
            }
        }
        mmio_write32(ENDPTSETUPSTAT, 1);
    }

    let bm_req = setup[0];
    let b_req = setup[1];
    let w_val = u16::from_le_bytes([setup[2], setup[3]]);
    let w_idx = u16::from_le_bytes([setup[4], setup[5]]);
    let w_len = u16::from_le_bytes([setup[6], setup[7]]);
    let high_speed = unsafe { ((mmio_read32(PORTSC1) >> 9) & 1) != 0 };

    match (bm_req & 0x60, b_req) {
        // Standard GET_DESCRIPTOR
        (0x00, 0x06) if (bm_req & 0x80) != 0 => {
            let desc_type = (w_val >> 8) as u8;
            let desc_idx = (w_val & 0xFF) as u8;
            let bytes: Option<&[u8]> = match desc_type {
                1 => Some(&DEVICE_DESCRIPTOR),
                2 => Some(if high_speed {
                    &HS_CONFIG_DESCRIPTOR
                } else {
                    &FS_CONFIG_DESCRIPTOR
                }),
                6 => Some(&DEVICE_QUALIFIER_DESCRIPTOR),
                3 => match desc_idx {
                    0 => Some(&STR_0_LANGID),
                    1 => Some(&STR_1_MFR),
                    2 => Some(&STR_2_PROD),
                    3 => Some(&STR_3_SER),
                    4 => Some(&STR_4_CFG),
                    5 => Some(&STR_5_AUD),
                    6 => Some(&STR_6_MIDI),
                    _ => None,
                },
                _ => None,
            };
            if let Some(d) = bytes {
                unsafe { ep0_send(d, w_len) };
            } else {
                unsafe { mmio_modify32(ENDPTCTRL0, |c| c | (1 << 16) | (1 << 0)) };
            }
        }
        // Standard SET_ADDRESS
        (0x00, 0x05) => {
            let addr = (w_val & 0x7F) as u8;
            PENDING_ADDR.store(addr, Ordering::Relaxed);
            // Set USBADRA (bit 24) + USBADR ([31:25]): HW switches after IN status ACK
            unsafe {
                mmio_write32(DEVICEADDR, ((addr as u32) << 25) | (1 << 24));
                ep0_zlp_ack();
            }
        }
        // Standard GET_CONFIGURATION
        (0x00, 0x08) if (bm_req & 0x80) != 0 => {
            let c = u8::from(is_configured());
            unsafe { ep0_send(&[c], w_len) };
        }
        // Standard SET_CONFIGURATION
        (0x00, 0x09) => {
            unsafe {
                if (w_val & 0xFF) != 0 {
                    configure_midi_endpoints();
                } else {
                    configure_ep1_in(0);
                    configure_ep1_out(0);
                    CONFIGURED.store(false, Ordering::Release);
                }
                ep0_zlp_ack();
            }
        }
        // Standard GET_INTERFACE
        (0x00, 0x0A) if (bm_req & 0x80) != 0 => {
            let alt = match w_idx & 0xFF {
                1 => EP1_IN_ALT.load(Ordering::Acquire),
                2 => EP1_OUT_ALT.load(Ordering::Acquire),
                _ => 0,
            };
            unsafe { ep0_send(&[alt], w_len) };
        }
        // Standard SET_INTERFACE
        (0x00, 0x0B) => unsafe {
            let alt = (w_val & 0xFF) as u8;
            match w_idx & 0xFF {
                1 => configure_ep1_in(alt),
                2 => configure_ep1_out(alt),
                _ => {}
            }
            ep0_zlp_ack();
        },
        // Standard GET_STATUS
        (0x00, 0x00) => unsafe { ep0_send(&[0x00, 0x00], w_len) },
        // UAC2 class SET_CUR (`bmRequestType = 0x21`, `bRequest = 0x01`)
        (0x20, 0x01) if (bm_req & 0x80) == 0 => {
            let entity = (w_idx >> 8) as u8;
            let cs = (w_val >> 8) as u8;
            let rx_n = (w_len as usize).min(64);
            EP0_PENDING_OUT_ENTITY.store(entity, Ordering::Relaxed);
            EP0_PENDING_OUT_CS.store(cs, Ordering::Relaxed);
            EP0_PENDING_OUT_LEN.store(rx_n as u16, Ordering::Release);
            unsafe {
                if rx_n > 0 {
                    let dtd_out = DTD_EP0_OUT.get_mut();
                    let rx_buf = EP0_RX_BUF.get_mut();
                    prime_ep(0, dtd_out, rx_buf.0.as_ptr() as u32, rx_n);
                } else {
                    ep0_zlp_ack();
                }
            }
        }
        // UAC2 class GET_CUR (`bmRequestType = 0xA1`, `bRequest = 0x01`)
        (0x20, 0x01) if (bm_req & 0x80) != 0 => {
            let entity = (w_idx >> 8) as u8;
            let cs = (w_val >> 8) as u8;
            match (entity, cs) {
                (0x11, 0x02) => {
                    // CS_CLOCK_VALID_CONTROL -> valid (1)
                    unsafe { ep0_send(&[1u8], w_len) };
                }
                (0x11, _) => {
                    // CS_SAM_FREQ_CONTROL -> current sample rate
                    let rate = UAC2_SAMPLE_RATE.load(Ordering::Acquire).to_le_bytes();
                    unsafe { ep0_send(&rate, w_len) };
                }
                (0x09, 0x01) => {
                    let m = FU09_MUTE.load(Ordering::Relaxed);
                    unsafe { ep0_send(&[m], w_len) };
                }
                (0x0C, 0x01) => {
                    let m = FU0C_MUTE.load(Ordering::Relaxed);
                    unsafe { ep0_send(&[m], w_len) };
                }
                (0x09, 0x02) => {
                    let v = FU09_VOL.load(Ordering::Relaxed).to_le_bytes();
                    unsafe { ep0_send(&v, w_len) };
                }
                (0x0C, 0x02) => {
                    let v = FU0C_VOL.load(Ordering::Relaxed).to_le_bytes();
                    unsafe { ep0_send(&v, w_len) };
                }
                _ => {
                    if w_len <= 1 {
                        unsafe { ep0_send(&[0u8], w_len) };
                    } else if w_len == 2 {
                        unsafe { ep0_send(&[0u8, 0u8], w_len) };
                    } else {
                        let rate = UAC2_SAMPLE_RATE.load(Ordering::Acquire).to_le_bytes();
                        unsafe { ep0_send(&rate, w_len) };
                    }
                }
            }
        }
        // UAC2 class GET_RANGE (`bmRequestType = 0xA1`, `bRequest = 0x02`)
        (0x20, 0x02) if (bm_req & 0x80) != 0 => {
            let entity = (w_idx >> 8) as u8;
            let cs = (w_val >> 8) as u8;
            if (entity == 0x09 || entity == 0x0C) && cs == 0x02 {
                // Feature Unit volume range (`stock 0x23e90`: 1 subrange, min=-48 dB 0xD000, max=0 dB 0x0000, res=0.5 dB 0x0080)
                let r: [u8; 8] = [0x01, 0x00, 0x00, 0xD0, 0x00, 0x00, 0x80, 0x00];
                unsafe { ep0_send(&r, w_len) };
            } else {
                // Clock Source 0x11 sample-rate subrange: lock host to hardware 48 kHz crystal (min=48000, max=48000, res=0)
                let mut r = [0u8; 14];
                r[0..2].copy_from_slice(&1u16.to_le_bytes());
                r[2..6].copy_from_slice(&48_000u32.to_le_bytes());
                r[6..10].copy_from_slice(&48_000u32.to_le_bytes());
                unsafe { ep0_send(&r, w_len) };
            }
        }
        _ => unsafe { mmio_modify32(ENDPTCTRL0, |c| c | (1 << 16) | (1 << 0)) },
    }
}

fn with_usb_irq_masked<R>(f: impl FnOnce() -> R) -> R {
    let primask: u32;
    unsafe {
        core::arch::asm!("mrs {}, PRIMASK", "cpsid i", out(reg) primask, options(nomem, nostack));
    }
    let res = f();
    if (primask & 1) == 0 {
        unsafe {
            core::arch::asm!("cpsie i", options(nomem, nostack));
        }
    }
    res
}

fn push_midi_rx_byte(b: u8) {
    let head = MIDI_RX_HEAD.load(Ordering::Relaxed);
    let next = ((head as usize + 1) % MIDI_RX_RING_LEN) as u16;
    if next != MIDI_RX_TAIL.load(Ordering::Acquire) {
        let ring = unsafe { MIDI_RX_RING.get_mut() };
        ring[head as usize] = b;
        MIDI_RX_HEAD.store(next, Ordering::Release);
    }
}

/// Pops one MIDI/SysEx payload byte received on `EP3 OUT` (`0x03`).
pub fn poll_midi_rx_byte() -> Option<u8> {
    let tail = MIDI_RX_TAIL.load(Ordering::Relaxed);
    if tail == MIDI_RX_HEAD.load(Ordering::Acquire) {
        None
    } else {
        let ring = unsafe { MIDI_RX_RING.get_mut() };
        let b = ring[tail as usize];
        let next = ((tail as usize + 1) % MIDI_RX_RING_LEN) as u16;
        MIDI_RX_TAIL.store(next, Ordering::Release);
        Some(b)
    }
}

unsafe fn push_tx_packet_unlocked(b0: u8, b1: u8, b2: u8, b3: u8) -> bool {
    let head = MIDI_TX_HEAD.load(Ordering::Relaxed) as usize;
    let tail = MIDI_TX_TAIL.load(Ordering::Acquire) as usize;
    let used = (head + MIDI_TX_RING_LEN - tail) % MIDI_TX_RING_LEN;
    if used + 4 >= MIDI_TX_RING_LEN {
        return false;
    }
    let ring = unsafe { MIDI_TX_RING.get_mut() };
    ring[head] = b0;
    ring[(head + 1) % MIDI_TX_RING_LEN] = b1;
    ring[(head + 2) % MIDI_TX_RING_LEN] = b2;
    ring[(head + 3) % MIDI_TX_RING_LEN] = b3;
    MIDI_TX_HEAD.store(((head + 4) % MIDI_TX_RING_LEN) as u16, Ordering::Release);
    true
}

unsafe fn kick_midi_tx_unlocked() {
    if !is_configured() {
        return;
    }
    let dtd = unsafe { DTD_EP3_IN.get_mut() };
    if (dtd.token & DTD_ACTIVE) != 0 {
        return;
    }
    let tail = MIDI_TX_TAIL.load(Ordering::Relaxed) as usize;
    let head = MIDI_TX_HEAD.load(Ordering::Acquire) as usize;
    if tail == head {
        return;
    }
    let high_speed = unsafe { ((mmio_read32(PORTSC1) >> 9) & 1) != 0 };
    let max_len: usize = if high_speed { 512 } else { 64 };
    let avail = (head + MIDI_TX_RING_LEN - tail) % MIDI_TX_RING_LEN;
    let count = (avail.min(max_len)) & !3;
    if count == 0 {
        return;
    }
    let ring = unsafe { MIDI_TX_RING.get_mut() };
    let tx_buf = unsafe { EP3_TX_BUF.get_mut() };
    for i in 0..count {
        tx_buf.0[i] = ring[(tail + i) % MIDI_TX_RING_LEN];
    }
    MIDI_TX_TAIL.store(((tail + count) % MIDI_TX_RING_LEN) as u16, Ordering::Release);
    unsafe { prime_ep(7, dtd, tx_buf.0.as_ptr() as u32, count) };
}

/// Encodes a complete MIDI SysEx message `[0xF0, ..., 0xF7]` as 4-byte USB-MIDI events on `EP3 IN`.
pub unsafe fn send_midi_sysex(sysex: &[u8]) -> bool {
    if !is_configured() || sysex.is_empty() {
        return false;
    }
    with_usb_irq_masked(|| unsafe {
        let mut idx = 0usize;
        while idx < sysex.len() {
            let rem = sysex.len() - idx;
            let ok = if rem > 3 {
                let p = push_tx_packet_unlocked(0x04, sysex[idx], sysex[idx + 1], sysex[idx + 2]);
                idx += 3;
                p
            } else if rem == 3 {
                let p = push_tx_packet_unlocked(0x07, sysex[idx], sysex[idx + 1], sysex[idx + 2]);
                idx += 3;
                p
            } else if rem == 2 {
                let p = push_tx_packet_unlocked(0x06, sysex[idx], sysex[idx + 1], 0);
                idx += 2;
                p
            } else {
                let p = push_tx_packet_unlocked(0x05, sysex[idx], 0, 0);
                idx += 1;
                p
            };
            if !ok {
                kick_midi_tx_unlocked();
                return false;
            }
        }
        kick_midi_tx_unlocked();
        true
    })
}

/// Encodes a 1-, 2-, or 3-byte short MIDI message into a 4-byte USB-MIDI Event Packet on `EP3 IN`.
pub unsafe fn send_midi_short(msg: &[u8]) -> bool {
    if !is_configured() || msg.is_empty() {
        return false;
    }
    let st = msg[0];
    let (cin, b1, b2, b3) = if st >= 0xF8 {
        (0x0F, st, 0, 0)
    } else if matches!(st & 0xF0, 0xC0 | 0xD0) && msg.len() >= 2 {
        (st >> 4, st, msg[1] & 0x7F, 0)
    } else if matches!(st & 0xF0, 0x80 | 0x90 | 0xA0 | 0xB0 | 0xE0) && msg.len() >= 3 {
        (st >> 4, st, msg[1] & 0x7F, msg[2] & 0x7F)
    } else {
        return false;
    };
    with_usb_irq_masked(|| unsafe {
        let ok = push_tx_packet_unlocked(cin, b1, b2, b3);
        kick_midi_tx_unlocked();
        ok
    })
}

/// Waits briefly until queued USB-MIDI TX packets drain from `EP3 IN` (used before bootloader reboot).
pub fn flush_midi_tx(max_spins: u32) {
    for _ in 0..max_spins {
        with_usb_irq_masked(|| unsafe { kick_midi_tx_unlocked() });
        let idle = MIDI_TX_TAIL.load(Ordering::Acquire) == MIDI_TX_HEAD.load(Ordering::Acquire)
            && unsafe { (DTD_EP3_IN.get_mut().token & DTD_ACTIVE) == 0 };
        if idle {
            break;
        }
        core::hint::spin_loop();
    }
}

unsafe fn process_ep3_out() {
    let high_speed = unsafe { ((mmio_read32(PORTSC1) >> 9) & 1) != 0 };
    let max_len: usize = if high_speed { 512 } else { 64 };
    let dtd = unsafe { DTD_EP3_OUT.get_mut() };
    let rem = ((dtd.token >> 16) & 0x7FFF) as usize;
    let rx_len = max_len.saturating_sub(rem);
    let rx_buf = unsafe { EP3_RX_BUF.get_mut() };

    for pkt in rx_buf.0[..rx_len].chunks_exact(4) {
        let cin = pkt[0] & 0x0F;
        let payload_len = match cin {
            0x5 | 0xF => 1,
            0x2 | 0x6 | 0xC | 0xD => 2,
            0x3 | 0x4 | 0x7 | 0x8..=0xB | 0xE => 3,
            _ => 0,
        };
        for &b in &pkt[1..1 + payload_len] {
            push_midi_rx_byte(b);
        }
    }

    unsafe { prime_ep(6, dtd, rx_buf.0.as_ptr() as u32, max_len) };
}

/// Services pending `USB_OTG1` (`0x402E_0000`) device interrupts (called from `USB_OTG1_IRQHandler`).
pub unsafe fn handle_irq() {
    let sts = unsafe { mmio_read32(USBSTS) };
    if sts == 0 {
        return;
    }
    unsafe { mmio_write32(USBSTS, sts) }; // W1C

    // USB Reset (URI bit 6)
    if (sts & (1 << 6)) != 0 {
        USB_AUDIO_EPOCH.fetch_add(1, Ordering::Relaxed);
        unsafe {
            let setup_stat = mmio_read32(ENDPTSETUPSTAT);
            mmio_write32(ENDPTSETUPSTAT, setup_stat);
            let comp = mmio_read32(ENDPTCOMPLETE);
            mmio_write32(ENDPTCOMPLETE, comp);
            mmio_write32(ENDPTFLUSH, 0xFFFF_FFFF);
            mmio_write32(DEVICEADDR, 0);
        }
        MIDI_TX_HEAD.store(0, Ordering::Release);
        MIDI_TX_TAIL.store(0, Ordering::Release);
        EP1_IN_ALT.store(0, Ordering::Release);
        EP1_OUT_ALT.store(0, Ordering::Release);
        EP0_PENDING_OUT_LEN.store(0, Ordering::Release);
        PENDING_ADDR.store(0, Ordering::Relaxed);
        CONFIGURED.store(false, Ordering::Release);
    }

    // USB Interrupt (`UI` bit 0) and USB Error Interrupt (`UEI` bit 1): reap ENDPTCOMPLETE even after transaction error so dTDs re-prime!
    if (sts & ((1 << 0) | (1 << 1))) != 0 {
        if unsafe { (mmio_read32(ENDPTSETUPSTAT) & 1) != 0 } {
            unsafe { handle_setup_packet() };
        }
        let complete = unsafe { mmio_read32(ENDPTCOMPLETE) };
        if complete != 0 {
            unsafe { mmio_write32(ENDPTCOMPLETE, complete) };
            // EP0 OUT data stage completion -> bit 0
            if (complete & (1 << 0)) != 0 {
                let plen = EP0_PENDING_OUT_LEN.swap(0, Ordering::AcqRel) as usize;
                if plen > 0 {
                    let entity = EP0_PENDING_OUT_ENTITY.load(Ordering::Relaxed);
                    let cs = EP0_PENDING_OUT_CS.load(Ordering::Relaxed);
                    let rx_buf = unsafe { &EP0_RX_BUF.get_mut().0[..plen.min(64)] };
                    match (entity, cs) {
                        (0x11, 0x01) if rx_buf.len() >= 4 => {
                            let sr = u32::from_le_bytes([rx_buf[0], rx_buf[1], rx_buf[2], rx_buf[3]]);
                            if sr == 44_100 || sr == 48_000 {
                                if UAC2_SAMPLE_RATE.swap(sr, Ordering::AcqRel) != sr {
                                    USB_AUDIO_EPOCH.fetch_add(1, Ordering::Relaxed);
                                }
                            }
                        }
                        (0x09, 0x01) if !rx_buf.is_empty() => {
                            FU09_MUTE.store(rx_buf[0], Ordering::Relaxed);
                        }
                        (0x0C, 0x01) if !rx_buf.is_empty() => {
                            FU0C_MUTE.store(rx_buf[0], Ordering::Relaxed);
                        }
                        (0x09, 0x02) if rx_buf.len() >= 2 => {
                            FU09_VOL.store(
                                u16::from_le_bytes([rx_buf[0], rx_buf[1]]),
                                Ordering::Relaxed,
                            );
                        }
                        (0x0C, 0x02) if rx_buf.len() >= 2 => {
                            FU0C_VOL.store(
                                u16::from_le_bytes([rx_buf[0], rx_buf[1]]),
                                Ordering::Relaxed,
                            );
                        }
                        _ => {}
                    }
                    unsafe { ep0_zlp_ack() };
                }
            }
            // EP1 OUT (UAC2 playback ISO) completion -> bit 1
            if (complete & (1 << 1)) != 0 {
                unsafe { process_ep1_out_complete() };
            }
            // EP1 IN (UAC2 capture ISO) completion -> bit 17 (16 + 1)
            if (complete & (1 << 17)) != 0 {
                unsafe { process_ep1_in_complete() };
            }
            // EP3 OUT completion -> bit 3
            if (complete & (1 << 3)) != 0 {
                unsafe { process_ep3_out() };
            }
            // EP3 IN completion -> bit 19 (16 + 3)
            if (complete & (1 << 19)) != 0 {
                unsafe { kick_midi_tx_unlocked() };
            }
        }
    }
}
