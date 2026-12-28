// SPDX-License-Identifier: GPL-3.0-only
// OpenGP150-Loader — Interactive OCRAM SDP RAM flash-loader for i.MX RT106x (GP-150).
// Booting this payload NEVER writes flash or status registers: it initializes FlexSPI1 for
// read-only JEDEC/SR1/SR2/SR3 inspection over USB-MIDI SysEx, and performs status-register
// unlock or sector 0x38000 erase/program/readback verification only when explicitly commanded.

#![cfg_attr(target_os = "none", no_std)]
#![cfg_attr(target_os = "none", no_main)]

#[cfg(not(target_os = "none"))]
fn main() {}

#[cfg(target_os = "none")]
mod loader {
    use core::arch::naked_asm;
    use core::cell::UnsafeCell;
    use core::panic::PanicInfo;
    use core::sync::atomic::{AtomicBool, AtomicU16, Ordering};
    use opengp150_core::fcb::IMXRT_IVT_HEADER;
    use opengp150_core::{
        crc8, CustomFwInfo, CMD_CUSTOM_FL_CLEAR_SR, CMD_CUSTOM_FL_INSPECT,
        CMD_CUSTOM_FL_REBOOT_BL, CMD_CUSTOM_FL_TEST_SECTOR, CMD_CUSTOM_INFO, CMD_SESSION_OPEN,
    };
    use opengp150_recover::bare::{
        disable_mpu_and_caches, disable_watchdogs, dsb, enable_usb1_phy_clock, exec_ip_cmd,
        init_clocks_and_flexspi, m32, r32, read_flash, read_jedec_and_status,
        reboot_to_bootloader, w32, wait_mask32, wait_wip_clear, zero_bss, BootData, BootIvt,
        CCM_CSCMR1, MCR0, Seq, STS0,
    };

    #[unsafe(link_section = ".boot_data")]
    #[used]
    pub static BOOT_DATA: BootData = BootData {
        start: 0x2020_8000,
        length: 0x2_0000,
        plugin: 0,
    };

    #[unsafe(link_section = ".ivt")]
    #[used]
    pub static IVT: BootIvt = BootIvt {
        hdr: IMXRT_IVT_HEADER,
        entry: RecoverEntry,
        reserved1: 0,
        dcd: 0,
        boot_data: &raw const BOOT_DATA,
        self_ptr: &raw const IVT,
        csf: 0,
        reserved2: 0,
    };

    #[unsafe(no_mangle)]
    #[unsafe(link_section = ".text.RecoverEntry")]
    #[unsafe(naked)]
    pub unsafe extern "C" fn RecoverEntry() -> ! {
        naked_asm!(
            "cpsid i",
            "ldr sp, =0x20008000",
            "dsb",
            "isb",
            "bl {entry}",
            "1: wfi",
            "b 1b",
            entry = sym loader_main,
        );
    }

    // ---- Minimal polling USB_OTG1 (0x402E_0000) USB-MIDI driver running in OCRAM ----
    const USB1_BASE: usize = 0x402E_0000;
    const USBPHY1_BASE: usize = 0x400D_9000;
    const PMU_REG_3P0: usize = 0x400D_8120;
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
    const ENDPTCOMPLETE: usize = USB1_BASE + 0x1BC;
    const ENDPTCTRL0: usize = USB1_BASE + 0x1C0;
    const ENDPTCTRL3: usize = USB1_BASE + 0x1CC;
    const USBPHY1_PWD: usize = USBPHY1_BASE + 0x00;
    const USBPHY1_CTRL_SET: usize = USBPHY1_BASE + 0x34;
    const USBPHY1_CTRL_CLR: usize = USBPHY1_BASE + 0x38;
    const DTD_NEXT_TERMINATE: u32 = 1 << 0;
    const DTD_ACTIVE: u32 = 1 << 7;
    const DTD_IOC: u32 = 1 << 15;

    static DEVICE_DESCRIPTOR: [u8; 18] = [
        0x12, 0x01, 0x00, 0x02, 0xEF, 0x02, 0x01, 0x40, 0xEF, 0x84, 0x86, 0x01, 0x01, 0x01, 0x01,
        0x02, 0x03, 0x01,
    ];
    static DEVICE_QUALIFIER_DESCRIPTOR: [u8; 10] =
        [0x0A, 0x06, 0x00, 0x02, 0xEF, 0x02, 0x01, 0x40, 0x00, 0x00];

    static FS_CONFIG_DESCRIPTOR: [u8; 247] = [
        0x09, 0x02, 0xF7, 0x00, 0x03, 0x01, 0x04, 0x80, 0x32, 0x08, 0x0B, 0x00, 0x03, 0x01, 0x00,
        0x20, 0x00, 0x09, 0x04, 0x00, 0x00, 0x00, 0x01, 0x01, 0x20, 0x05, 0x09, 0x24, 0x01, 0x00,
        0x02, 0x08, 0x6F, 0x00, 0x00, 0x08, 0x24, 0x0A, 0x11, 0x03, 0x07, 0x00, 0x00, 0x11, 0x24,
        0x02, 0x08, 0x01, 0x02, 0x00, 0x11, 0x02, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x12, 0x24, 0x06, 0x09, 0x08, 0x0F, 0x00, 0x00, 0x00, 0x0F, 0x00, 0x00, 0x00, 0x0F, 0x00,
        0x00, 0x00, 0x00, 0x0C, 0x24, 0x03, 0x0A, 0x01, 0x01, 0x00, 0x09, 0x11, 0x00, 0x00, 0x00,
        0x11, 0x24, 0x02, 0x0B, 0x01, 0x01, 0x00, 0x11, 0x02, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00, 0x00, 0x12, 0x24, 0x06, 0x0C, 0x0B, 0x0F, 0x00, 0x00, 0x00, 0x0F, 0x00, 0x00, 0x00,
        0x0F, 0x00, 0x00, 0x00, 0x00, 0x0C, 0x24, 0x03, 0x0D, 0x01, 0x03, 0x00, 0x0C, 0x11, 0x00,
        0x00, 0x00, 0x09, 0x04, 0x01, 0x00, 0x00, 0x01, 0x02, 0x20, 0x00, 0x09, 0x04, 0x01, 0x01,
        0x01, 0x01, 0x02, 0x20, 0x00, 0x10, 0x24, 0x01, 0x0A, 0x00, 0x01, 0x01, 0x00, 0x00, 0x00,
        0x02, 0x00, 0x00, 0x00, 0x00, 0x00, 0x06, 0x24, 0x02, 0x01, 0x04, 0x18, 0x07, 0x05, 0x81,
        0x25, 0x00, 0x01, 0x01, 0x08, 0x25, 0x01, 0x00, 0x00, 0x02, 0x00, 0x00, 0x09, 0x04, 0x02,
        0x00, 0x00, 0x01, 0x02, 0x20, 0x00, 0x09, 0x04, 0x02, 0x01, 0x01, 0x01, 0x02, 0x20, 0x00,
        0x10, 0x24, 0x01, 0x0B, 0x00, 0x01, 0x01, 0x00, 0x00, 0x00, 0x02, 0x00, 0x00, 0x00, 0x00,
        0x00, 0x06, 0x24, 0x02, 0x01, 0x04, 0x18, 0x07, 0x05, 0x01, 0x05, 0x00, 0x01, 0x01, 0x08,
        0x25, 0x01, 0x00, 0x00, 0x02, 0x00, 0x00,
    ];

    static HS_CONFIG_DESCRIPTOR: [u8; 437] = [
        0x09, 0x02, 0xB5, 0x01, 0x04, 0x01, 0x04, 0x80, 0x32, 0x08, 0x0B, 0x00, 0x03, 0x01, 0x00,
        0x20, 0x00, 0x09, 0x04, 0x00, 0x00, 0x00, 0x01, 0x01, 0x20, 0x05, 0x09, 0x24, 0x01, 0x00,
        0x02, 0x08, 0x7F, 0x00, 0x00, 0x08, 0x24, 0x0A, 0x11, 0x03, 0x07, 0x00, 0x00, 0x11, 0x24,
        0x02, 0x08, 0x01, 0x02, 0x00, 0x11, 0x06, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x22, 0x24, 0x06, 0x09, 0x08, 0x0F, 0x00, 0x00, 0x00, 0x0F, 0x00, 0x00, 0x00, 0x0F, 0x00,
        0x00, 0x00, 0x0F, 0x00, 0x00, 0x00, 0x0F, 0x00, 0x00, 0x00, 0x0F, 0x00, 0x00, 0x00, 0x0F,
        0x00, 0x00, 0x00, 0x00, 0x0C, 0x24, 0x03, 0x0A, 0x01, 0x01, 0x00, 0x09, 0x11, 0x00, 0x00,
        0x00, 0x11, 0x24, 0x02, 0x0B, 0x01, 0x01, 0x00, 0x11, 0x04, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00, 0x00, 0x00, 0x1A, 0x24, 0x06, 0x0C, 0x0B, 0x0F, 0x00, 0x00, 0x00, 0x0F, 0x00, 0x00,
        0x00, 0x0F, 0x00, 0x00, 0x00, 0x0F, 0x00, 0x00, 0x00, 0x0F, 0x00, 0x00, 0x00, 0x00, 0x0C,
        0x24, 0x03, 0x0D, 0x01, 0x03, 0x00, 0x0C, 0x11, 0x00, 0x00, 0x00, 0x09, 0x04, 0x01, 0x00,
        0x00, 0x01, 0x02, 0x20, 0x00, 0x09, 0x04, 0x01, 0x01, 0x01, 0x01, 0x02, 0x20, 0x00, 0x10,
        0x24, 0x01, 0x0A, 0x00, 0x01, 0x01, 0x00, 0x00, 0x00, 0x06, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x06, 0x24, 0x02, 0x01, 0x02, 0x10, 0x07, 0x05, 0x81, 0x25, 0x00, 0x01, 0x01, 0x08, 0x25,
        0x01, 0x00, 0x00, 0x02, 0x00, 0x00, 0x09, 0x04, 0x01, 0x02, 0x01, 0x01, 0x02, 0x20, 0x00,
        0x10, 0x24, 0x01, 0x0A, 0x00, 0x01, 0x01, 0x00, 0x00, 0x00, 0x06, 0x00, 0x00, 0x00, 0x00,
        0x00, 0x06, 0x24, 0x02, 0x01, 0x04, 0x18, 0x07, 0x05, 0x81, 0x25, 0x00, 0x01, 0x01, 0x08,
        0x25, 0x01, 0x00, 0x00, 0x02, 0x00, 0x00, 0x09, 0x04, 0x02, 0x00, 0x00, 0x01, 0x02, 0x20,
        0x00, 0x09, 0x04, 0x02, 0x01, 0x01, 0x01, 0x02, 0x20, 0x00, 0x10, 0x24, 0x01, 0x0B, 0x00,
        0x01, 0x01, 0x00, 0x00, 0x00, 0x04, 0x00, 0x00, 0x00, 0x00, 0x00, 0x06, 0x24, 0x02, 0x01,
        0x02, 0x10, 0x07, 0x05, 0x01, 0x05, 0x00, 0x01, 0x01, 0x08, 0x25, 0x01, 0x00, 0x00, 0x02,
        0x00, 0x00, 0x09, 0x04, 0x02, 0x02, 0x01, 0x01, 0x02, 0x20, 0x00, 0x10, 0x24, 0x01, 0x0B,
        0x00, 0x01, 0x01, 0x00, 0x00, 0x00, 0x04, 0x00, 0x00, 0x00, 0x00, 0x00, 0x06, 0x24, 0x02,
        0x01, 0x04, 0x18, 0x07, 0x05, 0x01, 0x05, 0x00, 0x01, 0x01, 0x08, 0x25, 0x01, 0x00, 0x00,
        0x02, 0x00, 0x00, 0x09, 0x04, 0x03, 0x00, 0x02, 0x01, 0x03, 0x00, 0x06, 0x07, 0x24, 0x01,
        0x00, 0x01, 0x41, 0x00, 0x06, 0x24, 0x02, 0x01, 0x01, 0x00, 0x06, 0x24, 0x02, 0x02, 0x02,
        0x00, 0x09, 0x24, 0x03, 0x01, 0x03, 0x01, 0x02, 0x01, 0x00, 0x09, 0x24, 0x03, 0x02, 0x04,
        0x01, 0x01, 0x01, 0x00, 0x09, 0x05, 0x03, 0x02, 0x00, 0x02, 0x00, 0x00, 0x00, 0x05, 0x25,
        0x01, 0x01, 0x01, 0x09, 0x05, 0x83, 0x02, 0x00, 0x02, 0x00, 0x00, 0x00, 0x05, 0x25, 0x01,
        0x01, 0x03,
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

    #[repr(align(512))]
    struct IoBuf([u8; 512]);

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

    static EP_LIST: SyncCell<EpList> = SyncCell::new(EpList([QueueHead::ZERO; 16]));
    static DTD_EP0_IN: SyncCell<Dtd> = SyncCell::new(Dtd::ZERO);
    static DTD_EP0_OUT: SyncCell<Dtd> = SyncCell::new(Dtd::ZERO);
    static DTD_EP3_OUT: SyncCell<Dtd> = SyncCell::new(Dtd::ZERO);
    static DTD_EP3_IN: SyncCell<Dtd> = SyncCell::new(Dtd::ZERO);
    static EP0_TX_BUF: SyncCell<IoBuf> = SyncCell::new(IoBuf([0; 512]));
    static EP0_RX_BUF: SyncCell<IoBuf> = SyncCell::new(IoBuf([0; 512]));
    static EP3_RX_BUF: SyncCell<IoBuf> = SyncCell::new(IoBuf([0; 512]));
    static EP3_TX_BUF: SyncCell<IoBuf> = SyncCell::new(IoBuf([0; 512]));

    const MIDI_RING_LEN: usize = 2048;
    static MIDI_RX_RING: SyncCell<[u8; MIDI_RING_LEN]> = SyncCell::new([0; MIDI_RING_LEN]);
    static MIDI_TX_RING: SyncCell<[u8; MIDI_RING_LEN]> = SyncCell::new([0; MIDI_RING_LEN]);
    static MIDI_RX_HEAD: AtomicU16 = AtomicU16::new(0);
    static MIDI_RX_TAIL: AtomicU16 = AtomicU16::new(0);
    static MIDI_TX_HEAD: AtomicU16 = AtomicU16::new(0);
    static MIDI_TX_TAIL: AtomicU16 = AtomicU16::new(0);
    static CONFIGURED: AtomicBool = AtomicBool::new(false);

    unsafe fn usb_init() {
        unsafe {
            enable_usb1_phy_clock();
            m32(PMU_REG_3P0, |v| (v & !0x1F00) | 0x1701);
            // Force USB disconnect briefly so macOS re-enumerates cleanly from 1FC9:0135 -> 84EF:0186.
            w32(USBINTR, 0);
            m32(USBCMD, |v| v & !1);
            dsb();
            let mut spin = 0u32;
            while spin < 4_000_000 {
                core::hint::spin_loop();
                spin += 1;
            }

            m32(USBCMD, |v| v | (1 << 1));
            let _ = wait_mask32(USBCMD, 1 << 1, false, 200_000);
            if (r32(DCCPARAMS) & 0x1F) < 4 {
                return;
            }

            w32(USBPHY1_CTRL_CLR, (1 << 31) | (1 << 30));
            w32(USBPHY1_PWD, 0);
            w32(USBPHY1_CTRL_SET, (1 << 14) | (1 << 15));
            w32(0x400D_81B4, 0x0018_0000);

            m32(USBMODE, |v| (v & !0x3) | 0x2);
            let ep_list = EP_LIST.get_mut();
            ep_list.0 = [QueueHead::ZERO; 16];
            ep_list.0[0].cap = (64 << 16) | (1 << 15);
            ep_list.0[1].cap = 64 << 16;

            dsb();
            w32(ENDPOINTLISTADDR, (ep_list as *const EpList) as u32);
            w32(USBSTS, 0xFFFF_FFFF);
            w32(USBINTR, 0);
            m32(USBCMD, |v| v | 1);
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
        unsafe {
            dsb();
            w32(ENDPTPRIME, bit);
        }
    }

    unsafe fn ep0_send(data: &[u8], w_length: u16) {
        let n = data.len().min(w_length as usize).min(512);
        let buf = unsafe { EP0_TX_BUF.get_mut() };
        buf.0[..n].copy_from_slice(&data[..n]);
        unsafe {
            prime_ep(1, DTD_EP0_IN.get_mut(), buf.0.as_ptr() as u32, n);
            prime_ep(0, DTD_EP0_OUT.get_mut(), EP0_RX_BUF.get_mut().0.as_ptr() as u32, 0);
        }
    }

    unsafe fn ep0_zlp_ack() {
        unsafe { prime_ep(1, DTD_EP0_IN.get_mut(), 0, 0) };
    }

    unsafe fn configure_midi_endpoints() {
        let high_speed = unsafe { ((r32(PORTSC1) >> 9) & 1) != 0 };
        let mps: u32 = if high_speed { 512 } else { 64 };
        let ep_list = unsafe { EP_LIST.get_mut() };
        ep_list.0[6].cap = (mps << 16) | (1 << 29);
        ep_list.0[7].cap = (mps << 16) | (1 << 29);
        unsafe {
            w32(
                ENDPTCTRL3,
                (2 << 2) | (1 << 6) | (1 << 7) | (2 << 18) | (1 << 22) | (1 << 23),
            );
            prime_ep(
                6,
                DTD_EP3_OUT.get_mut(),
                EP3_RX_BUF.get_mut().0.as_ptr() as u32,
                mps as usize,
            );
        }
        CONFIGURED.store(true, Ordering::Release);
    }

    unsafe fn handle_setup_packet() {
        let mut setup: [u8; 8];
        unsafe {
            loop {
                m32(USBCMD, |c| c | (1 << 13));
                setup = EP_LIST.get_mut().0[0].setup;
                if (r32(USBCMD) & (1 << 13)) != 0 {
                    m32(USBCMD, |c| c & !(1 << 13));
                    break;
                }
            }
            w32(ENDPTSETUPSTAT, 1);
        }
        let bm_req = setup[0];
        let b_req = setup[1];
        let w_val = u16::from_le_bytes([setup[2], setup[3]]);
        let w_idx = u16::from_le_bytes([setup[4], setup[5]]);
        let w_len = u16::from_le_bytes([setup[6], setup[7]]);
        let high_speed = unsafe { ((r32(PORTSC1) >> 9) & 1) != 0 };

        match (bm_req & 0x60, b_req) {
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
                    unsafe { m32(ENDPTCTRL0, |c| c | (1 << 16) | (1 << 0)) };
                }
            }
            (0x00, 0x05) => {
                let addr = (w_val & 0x7F) as u8;
                unsafe {
                    w32(DEVICEADDR, ((addr as u32) << 25) | (1 << 24));
                    ep0_zlp_ack();
                }
            }
            (0x00, 0x09) => unsafe {
                if (w_val & 0xFF) != 0 {
                    configure_midi_endpoints();
                } else {
                    CONFIGURED.store(false, Ordering::Release);
                }
                ep0_zlp_ack();
            },
            (0x00, 0x0B) => unsafe { ep0_zlp_ack() },
            (0x00, 0x00) => unsafe { ep0_send(&[0x00, 0x00], w_len) },
            (0x20, 0x01) if (bm_req & 0x80) != 0 => {
                let cs = (w_val >> 8) as u8;
                if cs == 0x02 {
                    unsafe { ep0_send(&[1u8], w_len) };
                } else if cs == 0x01 && (w_idx >> 8) != 0 && w_len <= 1 {
                    unsafe { ep0_send(&[0u8], w_len) };
                } else if w_len == 2 {
                    unsafe { ep0_send(&[0u8, 0u8], w_len) };
                } else {
                    unsafe { ep0_send(&48_000u32.to_le_bytes(), w_len) };
                }
            }
            (0x20, 0x02) if (bm_req & 0x80) != 0 => {
                let mut r = [0u8; 14];
                r[0..2].copy_from_slice(&1u16.to_le_bytes());
                r[2..6].copy_from_slice(&48_000u32.to_le_bytes());
                r[6..10].copy_from_slice(&48_000u32.to_le_bytes());
                unsafe { ep0_send(&r, w_len) };
            }
            _ => unsafe { m32(ENDPTCTRL0, |c| c | (1 << 16) | (1 << 0)) },
        }
    }

    fn push_midi_rx_byte(b: u8) {
        let head = MIDI_RX_HEAD.load(Ordering::Relaxed);
        let next = ((head as usize + 1) % MIDI_RING_LEN) as u16;
        if next != MIDI_RX_TAIL.load(Ordering::Acquire) {
            let ring = unsafe { MIDI_RX_RING.get_mut() };
            ring[head as usize] = b;
            MIDI_RX_HEAD.store(next, Ordering::Release);
        }
    }

    fn poll_midi_rx_byte() -> Option<u8> {
        let tail = MIDI_RX_TAIL.load(Ordering::Relaxed);
        if tail == MIDI_RX_HEAD.load(Ordering::Acquire) {
            None
        } else {
            let ring = unsafe { MIDI_RX_RING.get_mut() };
            let b = ring[tail as usize];
            MIDI_RX_TAIL.store(((tail as usize + 1) % MIDI_RING_LEN) as u16, Ordering::Release);
            Some(b)
        }
    }

    unsafe fn push_tx_packet(b0: u8, b1: u8, b2: u8, b3: u8) -> bool {
        let head = MIDI_TX_HEAD.load(Ordering::Relaxed) as usize;
        let tail = MIDI_TX_TAIL.load(Ordering::Acquire) as usize;
        let used = (head + MIDI_RING_LEN - tail) % MIDI_RING_LEN;
        if used + 4 >= MIDI_RING_LEN {
            return false;
        }
        let ring = unsafe { MIDI_TX_RING.get_mut() };
        ring[head] = b0;
        ring[(head + 1) % MIDI_RING_LEN] = b1;
        ring[(head + 2) % MIDI_RING_LEN] = b2;
        ring[(head + 3) % MIDI_RING_LEN] = b3;
        MIDI_TX_HEAD.store(((head + 4) % MIDI_RING_LEN) as u16, Ordering::Release);
        true
    }

    unsafe fn kick_midi_tx() {
        if !CONFIGURED.load(Ordering::Acquire) {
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
        let high_speed = unsafe { ((r32(PORTSC1) >> 9) & 1) != 0 };
        let max_len: usize = if high_speed { 512 } else { 64 };
        let avail = (head + MIDI_RING_LEN - tail) % MIDI_RING_LEN;
        let count = (avail.min(max_len)) & !3;
        if count == 0 {
            return;
        }
        let ring = unsafe { MIDI_TX_RING.get_mut() };
        let tx_buf = unsafe { EP3_TX_BUF.get_mut() };
        for i in 0..count {
            tx_buf.0[i] = ring[(tail + i) % MIDI_RING_LEN];
        }
        MIDI_TX_TAIL.store(((tail + count) % MIDI_RING_LEN) as u16, Ordering::Release);
        unsafe { prime_ep(7, dtd, tx_buf.0.as_ptr() as u32, count) };
    }

    unsafe fn send_midi_sysex(sysex: &[u8]) {
        if !CONFIGURED.load(Ordering::Acquire) || sysex.is_empty() {
            return;
        }
        let mut idx = 0usize;
        while idx < sysex.len() {
            let rem = sysex.len() - idx;
            let ok = if rem > 3 {
                let p = unsafe { push_tx_packet(0x04, sysex[idx], sysex[idx + 1], sysex[idx + 2]) };
                idx += 3;
                p
            } else if rem == 3 {
                let p = unsafe { push_tx_packet(0x07, sysex[idx], sysex[idx + 1], sysex[idx + 2]) };
                idx += 3;
                p
            } else if rem == 2 {
                let p = unsafe { push_tx_packet(0x06, sysex[idx], sysex[idx + 1], 0) };
                idx += 2;
                p
            } else {
                let p = unsafe { push_tx_packet(0x05, sysex[idx], 0, 0) };
                idx += 1;
                p
            };
            if !ok {
                break;
            }
        }
        unsafe { kick_midi_tx() };
    }

    unsafe fn process_ep3_out() {
        let high_speed = unsafe { ((r32(PORTSC1) >> 9) & 1) != 0 };
        let max_len: usize = if high_speed { 512 } else { 64 };
        let dtd = unsafe { DTD_EP3_OUT.get_mut() };
        let rem = ((dtd.token >> 16) & 0x7FFF) as usize;
        let rx_len = max_len.saturating_sub(rem);
        let rx_buf = unsafe { EP3_RX_BUF.get_mut() };
        for pkt in rx_buf.0[..rx_len].chunks_exact(4) {
            let cin = pkt[0] & 0x0F;
            let payload_len = match cin {
                0x2 | 0x5 | 0xC | 0xD | 0xF => 1,
                0x3 | 0x6 => 2,
                0x4 | 0x7 | 0x8..=0xB | 0xE => 3,
                _ => 0,
            };
            for &b in &pkt[1..1 + payload_len] {
                push_midi_rx_byte(b);
            }
        }
        unsafe { prime_ep(6, dtd, rx_buf.0.as_ptr() as u32, max_len) };
    }

    unsafe fn usb_poll() {
        let sts = unsafe { r32(USBSTS) };
        if sts != 0 {
            unsafe { w32(USBSTS, sts) };
            if (sts & (1 << 6)) != 0 {
                unsafe {
                    w32(ENDPTSETUPSTAT, r32(ENDPTSETUPSTAT));
                    w32(ENDPTCOMPLETE, r32(ENDPTCOMPLETE));
                    w32(ENDPTFLUSH, 0xFFFF_FFFF);
                    w32(DEVICEADDR, 0);
                }
                MIDI_TX_HEAD.store(0, Ordering::Release);
                MIDI_TX_TAIL.store(0, Ordering::Release);
                CONFIGURED.store(false, Ordering::Release);
            }
            if (sts & (1 << 0)) != 0 {
                if unsafe { (r32(ENDPTSETUPSTAT) & 1) != 0 } {
                    unsafe { handle_setup_packet() };
                }
                let complete = unsafe { r32(ENDPTCOMPLETE) };
                if complete != 0 {
                    unsafe { w32(ENDPTCOMPLETE, complete) };
                    if (complete & (1 << 3)) != 0 {
                        unsafe { process_ep3_out() };
                    }
                    if (complete & (1 << 19)) != 0 {
                        unsafe { kick_midi_tx() };
                    }
                }
            }
        }
        unsafe { kick_midi_tx() };
    }

    unsafe fn flush_and_detach() {
        for _ in 0..300_000 {
            unsafe { usb_poll() };
            let idle = MIDI_TX_TAIL.load(Ordering::Acquire) == MIDI_TX_HEAD.load(Ordering::Acquire)
                && unsafe { (DTD_EP3_IN.get_mut().token & DTD_ACTIVE) == 0 };
            if idle {
                break;
            }
            core::hint::spin_loop();
        }
        unsafe {
            w32(USBINTR, 0);
            m32(USBCMD, |v| v & !1);
            dsb();
        }
    }

    // ---- GP-150 SysEx Command Dispatcher ----
    fn emit_ack(tag: u8, ok: bool) {
        let mut syx = [0xF0, 0x7F, 0, 0, 0, if ok { 0 } else { 1 }, 0, tag & 0x7F, 0, 0xF7];
        syx[2] = crc8(&syx[3..9]) & 0x7F;
        unsafe { send_midi_sysex(&syx) };
    }

    fn emit_packet(sub: u8, cmd: u32, body: &[u8], tag: u8) {
        if 8 + body.len() > 240 {
            return;
        }
        let declared_len = (4 + body.len()) as u16;
        let mut msg = [0u8; 256];
        msg[0] = 0x01;
        msg[2..4].copy_from_slice(&declared_len.to_le_bytes());
        msg[4] = sub;
        msg[5] = ((cmd >> 16) & 0xFF) as u8;
        msg[6] = (cmd & 0xFF) as u8;
        msg[7] = ((cmd >> 8) & 0xFF) as u8;
        msg[8..8 + body.len()].copy_from_slice(body);
        let msg_len = 8 + body.len();
        msg[1] = crc8(&msg[4..msg_len]);

        const FRAME_CHUNK: usize = 0x78;
        let total_chunks = msg_len.div_ceil(FRAME_CHUNK).max(1);
        for seq in 0..total_chunks {
            let offset = seq * FRAME_CHUNK;
            let end = (offset + FRAME_CHUNK).min(msg_len);
            let slice = &msg[offset..end];
            let syx_len = 10 + slice.len() * 2;
            let mut syx = [0u8; 10 + FRAME_CHUNK * 2];
            syx[0] = 0xF0;
            syx[1] = 0x7F;
            syx[2] = 0;
            syx[3] = (msg_len & 0x7F) as u8;
            syx[4] = (msg_len >> 7) as u8;
            syx[5] = (offset & 0x7F) as u8;
            syx[6] = (offset >> 7) as u8;
            syx[7] = tag;
            syx[8] = seq as u8;
            for (i, &b) in slice.iter().enumerate() {
                syx[9 + i * 2] = b >> 4;
                syx[10 + i * 2] = b & 0x0F;
            }
            syx[2] = crc8(&syx[3..syx_len - 1]) & 0x7F;
            syx[syx_len - 1] = 0xF7;
            unsafe { send_midi_sysex(&syx[..syx_len]) };
        }
    }

    fn loader_info() -> CustomFwInfo {
        let mut info = CustomFwInfo::open_default();
        info.banner = [0; 16];
        let b = b"OpenGP150-Loader";
        info.banner[..b.len()].copy_from_slice(b);
        info.arch = [0; 16];
        let a = b"RT106x OCRAM";
        info.arch[..a.len()].copy_from_slice(a);
        info.version = [0, 1, 0];
        info
    }

    fn handle_sysex(
        sysex: &[u8],
        asm_buf: &mut [u8; 1024],
        exp_total: &mut usize,
        got_bytes: &mut usize,
        active_tag: &mut u8,
    ) {
        if sysex.len() < 10 || sysex[0] != 0xF0 || sysex[1] != 0x7F || sysex[sysex.len() - 1] != 0xF7
        {
            return;
        }
        let expected_hdr_crc = crc8(&sysex[3..sysex.len() - 1]) & 0x7F;
        if sysex[2] != expected_hdr_crc {
            return;
        }
        let total_len = (sysex[3] as usize) | ((sysex[4] as usize) << 7);
        let offset = (sysex[5] as usize) | ((sysex[6] as usize) << 7);
        let tag = sysex[7];
        if total_len == 0 {
            if sysex[5] == 0x01 {
                let mut syn_ack = [0xF0, 0x7F, 0, 0, 0, 0x02, sysex[6] & 0x02, 0, 0, 0xF7];
                syn_ack[2] = crc8(&syn_ack[3..9]) & 0x7F;
                unsafe { send_midi_sysex(&syn_ack) };
            }
            return;
        }
        if (sysex.len() & 1) != 0 {
            return;
        }
        let nibs = &sysex[9..sysex.len() - 1];
        let payload_len = nibs.len() / 2;
        if total_len < 8 || total_len > asm_buf.len() || offset + payload_len > total_len {
            return;
        }
        if offset == 0 || tag != *active_tag || total_len != *exp_total {
            *exp_total = total_len;
            *got_bytes = 0;
            *active_tag = tag;
        }
        for i in 0..payload_len {
            let hi = nibs[i * 2];
            let lo = nibs[i * 2 + 1];
            if hi > 0x0F || lo > 0x0F {
                return;
            }
            asm_buf[offset + i] = (hi << 4) | lo;
        }
        *got_bytes += payload_len;
        if *got_bytes < *exp_total {
            return;
        }

        let completed = &asm_buf[..*exp_total];
        let flags = completed[0];
        let expected_crc = completed[1];
        let inner = &completed[4..];
        if (flags & 1) != 0 && crc8(inner) != expected_crc {
            emit_ack(tag, false);
            return;
        }
        if inner.len() < 4 {
            return;
        }
        let _sub = inner[0];
        let cmd = ((inner[1] as u32) << 16) | ((inner[3] as u32) << 8) | (inner[2] as u32);
        let body = &inner[4..];

        match cmd {
            CMD_SESSION_OPEN => {
                emit_packet(
                    3,
                    CMD_SESSION_OPEN,
                    &[0x70, 0x10, 0x08, 0x00, 0x01, 0x00, 0x00, 0x00],
                    tag,
                );
            }
            CMD_CUSTOM_INFO => {
                let mut reply = [0u8; CustomFwInfo::WIRE_LEN];
                loader_info().encode(&mut reply);
                emit_packet(3, CMD_CUSTOM_INFO, &reply, tag);
            }
            CMD_CUSTOM_FL_INSPECT => {
                // Strictly read-only inspection of JEDEC ID, SR1/SR2/SR3, Sector 0 FCB & 0x38000.
                let (id_ok, id, sr1, sr2, sr3) = unsafe { read_jedec_and_status() };
                let mut out = [0u8; 16];
                out[0] = u8::from(id_ok);
                out[1..4].copy_from_slice(&id);
                if id_ok {
                    let mut fcb4 = [0u8; 4];
                    let mut app4 = [0u8; 4];
                    let mut q4 = [0u8; 4];
                    let fcb_ok = unsafe { read_flash(Seq::ReadSingle03, 0x0000_0000, &mut fcb4) };
                    let _ = unsafe { read_flash(Seq::ReadSingle03, 0x0003_8000, &mut app4) };
                    let quad_ok = unsafe { read_flash(Seq::QuadOutput6b, 0x0000_0000, &mut q4) };
                    out[4] = sr1;
                    out[5] = sr2;
                    out[6] = sr3;
                    out[7] = u8::from(quad_ok && fcb_ok && q4 == fcb4);
                    out[8..12].copy_from_slice(&fcb4);
                    out[12..16].copy_from_slice(&app4);
                } else {
                    out[4..8].copy_from_slice(&unsafe { r32(MCR0) }.to_le_bytes());
                    out[8..12].copy_from_slice(&unsafe { r32(STS0) }.to_le_bytes());
                    out[12..16].copy_from_slice(&unsafe { r32(CCM_CSCMR1) }.to_le_bytes());
                }
                emit_packet(3, CMD_CUSTOM_FL_INSPECT, &out, tag);
            }
            CMD_CUSTOM_FL_CLEAR_SR => {
                // Gated write: requires "UNLK" magic; clears protection bits to SR1=0x00, SR2=0x02.
                if body.len() < 6 || &body[0..4] != b"UNLK" {
                    emit_ack(tag, false);
                    return;
                }
                let set_sr3 = body[4] == 1;
                let target_sr3 = body[5];
                let (ok_before, _, b_sr1, b_sr2, b_sr3) = unsafe { read_jedec_and_status() };
                if ok_before {
                    unsafe {
                        // First try 2-byte 0x01 Write SR1+SR2 = [0x00, 0x02].
                        let both = [0x00u8, 0x02u8];
                        if exec_ip_cmd(Seq::WriteEnable, 0, None, None)
                            && exec_ip_cmd(Seq::WriteStatus1, 0, None, Some(&both))
                        {
                            let _ = wait_wip_clear();
                        }
                        let (_, _, c_sr1, c_sr2, _) = read_jedec_and_status();
                        if (c_sr1 & 0xFC) != 0x00 {
                            let s1 = [0x00u8];
                            if exec_ip_cmd(Seq::WriteEnable, 0, None, None)
                                && exec_ip_cmd(Seq::WriteStatus1, 0, None, Some(&s1))
                            {
                                let _ = wait_wip_clear();
                            }
                        }
                        if (c_sr2 & 0x43) != 0x02 {
                            let s2 = [0x02u8];
                            if exec_ip_cmd(Seq::WriteEnable, 0, None, None)
                                && exec_ip_cmd(Seq::WriteStatus2, 0, None, Some(&s2))
                            {
                                let _ = wait_wip_clear();
                            }
                        }
                        if set_sr3 {
                            let s3 = [target_sr3];
                            if exec_ip_cmd(Seq::WriteEnable, 0, None, None)
                                && exec_ip_cmd(Seq::WriteStatus3, 0, None, Some(&s3))
                            {
                                let _ = wait_wip_clear();
                            }
                        }
                    }
                }
                let (ok_after, _, a_sr1, a_sr2, a_sr3) = unsafe { read_jedec_and_status() };
                let cleared = ok_before
                    && ok_after
                    && (a_sr1 & 0xFC) == 0x00
                    && (a_sr2 & 0x43) == 0x02
                    && (!set_sr3 || a_sr3 == target_sr3);
                emit_packet(
                    3,
                    CMD_CUSTOM_FL_CLEAR_SR,
                    &[
                        u8::from(cleared),
                        b_sr1,
                        b_sr2,
                        b_sr3,
                        a_sr1,
                        a_sr2,
                        a_sr3,
                        0,
                    ],
                    tag,
                );
            }
            CMD_CUSTOM_FL_TEST_SECTOR => {
                // Gated flash test at 0x0003_8000 (app area; NEVER touches < 0x0003_8000).
                if body.len() < 4 || &body[0..4] != b"T38K" {
                    emit_ack(tag, false);
                    return;
                }
                const TEST_ADDR: u32 = 0x0003_8000;
                let mut erase_ok = false;
                let mut prog_ok = false;
                let mut rb03_ok = false;
                let mut rb0b_ok = false;
                let mut rb6b_ok = false;
                let mut pattern = [0u8; 256];
                for i in 0..256 {
                    pattern[i] = (i as u8) ^ 0xA5;
                }
                let mut rb = [0u8; 256];
                let mut rb03_head = [0u8; 4];

                unsafe {
                    if exec_ip_cmd(Seq::WriteEnable, 0, None, None)
                        && exec_ip_cmd(Seq::EraseSector4k, TEST_ADDR, None, None)
                        && wait_wip_clear()
                        && read_flash(Seq::ReadSingle03, TEST_ADDR, &mut rb)
                    {
                        erase_ok = rb.iter().all(|&b| b == 0xFF);
                    }
                    if erase_ok
                        && exec_ip_cmd(Seq::WriteEnable, 0, None, None)
                        && exec_ip_cmd(Seq::PageProgram02, TEST_ADDR, None, Some(&pattern))
                        && wait_wip_clear()
                    {
                        prog_ok = true;
                        if read_flash(Seq::ReadSingle03, TEST_ADDR, &mut rb) {
                            rb03_head.copy_from_slice(&rb[0..4]);
                            rb03_ok = rb == pattern;
                        }
                        if read_flash(Seq::FastRead0b, TEST_ADDR, &mut rb) {
                            rb0b_ok = rb == pattern;
                        }
                        if read_flash(Seq::QuadOutput6b, TEST_ADDR, &mut rb) {
                            rb6b_ok = rb == pattern;
                        }
                    }
                }
                let all_ok = erase_ok && prog_ok && rb03_ok && rb0b_ok && rb6b_ok;
                let mut out = [0u8; 10];
                out[0] = u8::from(all_ok);
                out[1] = u8::from(erase_ok);
                out[2] = u8::from(prog_ok);
                out[3] = u8::from(rb03_ok);
                out[4] = u8::from(rb0b_ok);
                out[5] = u8::from(rb6b_ok);
                out[6..10].copy_from_slice(&rb03_head);
                emit_packet(3, CMD_CUSTOM_FL_TEST_SECTOR, &out, tag);
            }
            CMD_CUSTOM_FL_REBOOT_BL => {
                emit_packet(3, CMD_CUSTOM_FL_REBOOT_BL, &[1, 0, 0, 0], tag);
                unsafe {
                    flush_and_detach();
                    reboot_to_bootloader();
                }
            }
            _ => emit_ack(tag, false),
        }
    }

    unsafe extern "C" {
        static mut __sbss: u32;
        static mut __ebss: u32;
    }

    extern "C" fn loader_main() -> ! {
        unsafe {
            zero_bss(&raw mut __sbss, &raw mut __ebss);
            disable_mpu_and_caches();
            disable_watchdogs();
            init_clocks_and_flexspi();
            usb_init();
        }

        let mut syx_frame = [0u8; 512];
        let mut syx_len = 0usize;
        let mut in_syx = false;
        let mut asm_buf = [0u8; 1024];
        let mut exp_total = 0usize;
        let mut got_bytes = 0usize;
        let mut active_tag = 0u8;

        loop {
            unsafe { usb_poll() };
            while let Some(b) = poll_midi_rx_byte() {
                if b == 0xF0 {
                    syx_len = 0;
                    in_syx = true;
                    syx_frame[syx_len] = b;
                    syx_len += 1;
                } else if in_syx {
                    if syx_len < syx_frame.len() {
                        syx_frame[syx_len] = b;
                        syx_len += 1;
                    } else {
                        in_syx = false;
                        syx_len = 0;
                    }
                    if b == 0xF7 && in_syx {
                        handle_sysex(
                            &syx_frame[..syx_len],
                            &mut asm_buf,
                            &mut exp_total,
                            &mut got_bytes,
                            &mut active_tag,
                        );
                        in_syx = false;
                        syx_len = 0;
                    }
                }
            }
        }
    }

    #[panic_handler]
    fn panic(_: &PanicInfo) -> ! {
        loop {
            unsafe {
                core::arch::asm!("wfe");
            }
        }
    }
}
