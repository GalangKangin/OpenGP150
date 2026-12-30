// SPDX-License-Identifier: GPL-3.0-only
// OpenGP150-FW — Clean-room bare-metal Cortex-M7F custom firmware entry point.

#![cfg_attr(target_os = "none", no_std)]
#![cfg_attr(target_os = "none", no_main)]

#[cfg(target_os = "none")]
mod clocks;
#[cfg(target_os = "none")]
mod controls_uart;
#[cfg(target_os = "none")]
mod edma;
#[cfg(target_os = "none")]
mod flexspi;
#[cfg(target_os = "none")]
mod hal;
#[cfg(target_os = "none")]
mod iomuxc;
#[cfg(target_os = "none")]
mod lpspi;
#[cfg(target_os = "none")]
mod sai_codec;
#[cfg(target_os = "none")]
mod usb1;

#[cfg(all(not(test), target_os = "none"))]
#[panic_handler]
fn panic(_info: &core::panic::PanicInfo) -> ! {
    unsafe {
        lpspi::lcd_draw_rect(0, 92, lpspi::LCD_WIDTH, 28, 0xF800);
        lpspi::lcd_draw_bytes(12, 98, b"PANIC!", 0xFFFF, 0xF800, 2);
    }
    loop {
        core::hint::spin_loop();
    }
}

#[cfg(target_os = "none")]
mod bare_metal {
    use core::cell::UnsafeCell;
    use core::ptr::{read_volatile, write_volatile};
    use core::sync::atomic::{AtomicBool, AtomicU8, AtomicU32, Ordering};

    use super::{clocks, controls_uart, edma, flexspi, hal, iomuxc, lpspi, sai_codec, usb1};
    use opengp150_core::bt_proto::BtLinkState;
    use opengp150_core::fw_node::{FwNode, FwSysExReceiver, MidiProcessOutcome};
    use opengp150_core::midi::{MidiByteParser, MidiMessage, MidiTransport, PresetMidiConfig};
    use opengp150_core::{
        AUDIO_BLOCK_SAMPLES, BLOCK_COUNT, GlobalSettings, PRESET_LEN, PresetControlMap,
        default_effect_id_for_category, effect_category_from_id, effect_param_descs,
    };

    /// Single-core Cortex-M7F static owner avoiding `static mut` UB.
    #[repr(transparent)]
    struct StaticCell<T>(UnsafeCell<T>);
    unsafe impl<T> Sync for StaticCell<T> {}

    impl<T> StaticCell<T> {
        const fn new(val: T) -> Self {
            Self(UnsafeCell::new(val))
        }

        /// Safety: caller must ensure exclusive single-core access (non-reentrant boot/main context).
        #[allow(clippy::mut_from_ref)]
        unsafe fn borrow_mut(&self) -> &mut T {
            unsafe { &mut *self.0.get() }
        }
    }

    #[used]
    #[unsafe(link_section = ".rodata")]
    static FW_BUILD_ID_BLOCK: [u8; opengp150_core::OGPB_BLOCK_LEN] =
        opengp150_core::FwBuildIdentity::current_block();

    #[unsafe(link_section = ".ocram_bss")]
    static FW_NODE: StaticCell<FwNode> = StaticCell::new(FwNode::new());
    #[unsafe(link_section = ".sdram_bss")]
    static SYSEX_RX: StaticCell<FwSysExReceiver> = StaticCell::new(FwSysExReceiver::new());
    #[unsafe(link_section = ".sdram_bss")]
    static BLE_SYSEX_RX: StaticCell<FwSysExReceiver> = StaticCell::new(FwSysExReceiver::new());
    #[unsafe(link_section = ".sdram_bss")]
    static BT_LINK: StaticCell<BtLinkState> = StaticCell::new(BtLinkState::new());
    #[unsafe(link_section = ".sdram_bss")]
    static SYSEX_FRAME_BUF: StaticCell<[u8; 2048]> = StaticCell::new([0u8; 2048]);
    #[unsafe(link_section = ".sdram_bss")]
    static BLE_SYX_BATCH: StaticCell<([[u8; 512]; 4], [usize; 4])> =
        StaticCell::new(([[0u8; 512]; 4], [0usize; 4]));
    #[unsafe(link_section = ".sdram_bss")]
    static TUNER_DEC4_BUF: StaticCell<[f32; opengp150_core::dsp::TUNER_DEC4_LEN]> =
        StaticCell::new([0.0; opengp150_core::dsp::TUNER_DEC4_LEN]);
    #[unsafe(link_section = ".sdram_bss")]
    static OTA_STAGE_BUF: StaticCell<[u8; opengp150_core::BULK_OTA_MAX_LEN]> =
        StaticCell::new([0u8; opengp150_core::BULK_OTA_MAX_LEN]);
    #[unsafe(link_section = ".sdram_bss")]
    static SDRAM_LOOPER_BUF_L: StaticCell<[i16; opengp150_core::looper::LOOPER_MAX_SAMPLES]> =
        StaticCell::new([0i16; opengp150_core::looper::LOOPER_MAX_SAMPLES]);
    #[unsafe(link_section = ".sdram_bss")]
    static SDRAM_LOOPER_UNDO_L: StaticCell<[i16; 2_160_000]> =
        StaticCell::new([0i16; 2_160_000]);
    #[unsafe(link_section = ".sdram_bss")]
    static SETLIST_BANK: StaticCell<opengp150_core::SetlistBank> =
        StaticCell::new(opengp150_core::SetlistBank::empty());
    #[unsafe(link_section = ".sdram_bss")]
    static SDRAM_USER_FX_BANK: StaticCell<opengp150_core::UserFxBank> =
        StaticCell::new(opengp150_core::UserFxBank::zeroed());
    const DMA_TX_WORDS: usize = AUDIO_BLOCK_SAMPLES * 4;  // 2 halves x 64 stereo frames (2 words/frame)
    const DMA_RX_WORDS: usize = AUDIO_BLOCK_SAMPLES * 12; // 2 halves x 64 3-line RX frames ([L0,L1,L2,R0,R1,R2] = 6 words/frame)
    #[unsafe(link_section = ".ocram_dma")]
    static DMA_RX_BUF: StaticCell<[i32; DMA_RX_WORDS]> = StaticCell::new([0i32; DMA_RX_WORDS]);
    #[unsafe(link_section = ".ocram_dma")]
    static DMA_TX_BUF: StaticCell<[i32; DMA_TX_WORDS]> = StaticCell::new([0i32; DMA_TX_WORDS]);
    static DUAL_ADC: StaticCell<opengp150_core::dsp::DualAdcInput> =
        StaticCell::new(opengp150_core::dsp::DualAdcInput::new());
    static TICK_MS: AtomicU32 = AtomicU32::new(0);
    static TE_FRAMES: AtomicU32 = AtomicU32::new(0);
    static ATOMIC_METER_PEAK_BITS: AtomicU32 = AtomicU32::new(0);
    static ATOMIC_INPUT_PEAK_BITS: AtomicU32 = AtomicU32::new(0);
    static ATOMIC_ADC_RAIL_CLIP: AtomicBool = AtomicBool::new(false);
    static ATOMIC_BT_I2S_PEAK_BITS: AtomicU32 = AtomicU32::new(0);
    static ATOMIC_AUX_I2S_PEAK_BITS: AtomicU32 = AtomicU32::new(0);
    static ATOMIC_OUTPUT_CLIP: AtomicBool = AtomicBool::new(false);
    static BT_AUDIO_ACTIVE: AtomicBool = AtomicBool::new(false);
    static HP_PLUGGED_STATE: AtomicBool = AtomicBool::new(false);
    static DRUM_TONE_ATOM: core::sync::atomic::AtomicU8 = core::sync::atomic::AtomicU8::new(50);
    static DRUM_PHONES_ONLY_ATOM: AtomicBool = AtomicBool::new(false);

    #[inline(always)]
    unsafe fn with_irq_off<R>(f: impl FnOnce() -> R) -> R {
        let primask: u32;
        unsafe {
            core::arch::asm!("mrs {}, primask", "cpsid i", out(reg) primask, options(nomem, nostack));
        }
        let res = f();
        if (primask & 1) == 0 {
            unsafe { core::arch::asm!("cpsie i", options(nomem, nostack)) };
        }
        res
    }

    unsafe extern "C" {
        static _stack_start: u32;
        static mut __sbss: u32;
        static mut __ebss: u32;
        static mut __socram_dma: u32;
        static mut __eocram_dma: u32;
        static mut __socram_bss: u32;
        static mut __eocram_bss: u32;
        static mut __ssdram_bss: u32;
        static mut __esdram_bss: u32;
        static mut __sdata: u32;
        static mut __edata: u32;
        static __sidata: u32;
    }

    #[repr(C)]
    #[derive(Clone, Copy)]
    pub union Vector {
        handler: unsafe extern "C" fn(),
        sp: *const u32,
    }

    unsafe impl Sync for Vector {}

    #[unsafe(link_section = ".text.Reset_Handler")]
    unsafe extern "C" fn reset_trampoline() {
        unsafe { Reset_Handler() }
    }

    #[unsafe(naked)]
    #[unsafe(link_section = ".text.Default_Handler")]
    unsafe extern "C" fn default_trampoline() {
        // Tail-branch so LR keeps EXC_RETURN and MSP/PSP stays at the real exception frame.
        core::arch::naked_asm!(
            "b {handler}",
            handler = sym Default_Handler,
        );
    }

    #[unsafe(link_section = ".text.itcm_irq")]
    unsafe extern "C" fn lpuart1_trampoline() {
        unsafe { LPUART1_IRQHandler() }
    }

    #[unsafe(link_section = ".text.itcm_irq")]
    unsafe extern "C" fn lpuart5_trampoline() {
        unsafe { LPUART5_IRQHandler() }
    }

    #[unsafe(link_section = ".text.itcm_irq")]
    unsafe extern "C" fn gpio1_0_15_trampoline() {
        unsafe { GPIO1_0_15_IRQHandler() }
    }

    #[unsafe(link_section = ".text.itcm_irq")]
    unsafe extern "C" fn usb_otg1_trampoline() {
        unsafe { USB_OTG1_IRQHandler() }
    }

    #[unsafe(link_section = ".text.itcm_irq")]
    unsafe extern "C" fn dma8_dma24_trampoline() {
        unsafe { DMA8_DMA24_IRQHandler() }
    }

    #[unsafe(link_section = ".text.itcm_irq")]
    unsafe extern "C" fn dma10_dma26_trampoline() {
        unsafe { DMA10_DMA26_IRQHandler() }
    }

    #[unsafe(link_section = ".text.itcm_irq")]
    unsafe extern "C" fn pit_trampoline() {
        unsafe { PIT_IRQHandler() }
    }

    const VECTOR_TABLE_LEN: usize = 176; // 16 Cortex-M exceptions + 160 i.MX RT106x NVIC IRQs

    const fn build_vector_table() -> [Vector; VECTOR_TABLE_LEN] {
        let mut table = [Vector {
            handler: default_trampoline,
        }; VECTOR_TABLE_LEN];
        table[0] = Vector {
            sp: &raw const _stack_start,
        };
        table[1] = Vector {
            handler: reset_trampoline,
        };
        // Vector 24 (NVIC IRQ 8): eDMA Ch8 / Ch24 (LPSPI1 TX / RX Bluetooth & BLE MIDI slave DMA)
        table[24] = Vector {
            handler: dma8_dma24_trampoline,
        };
        // Vector 26 (NVIC IRQ 10): eDMA Ch10 / Ch26 (SAI1 TX / RX audio ping-pong)
        table[26] = Vector {
            handler: dma10_dma26_trampoline,
        };
        // Vector 36 (NVIC IRQ 20): LPUART1 (DIN MIDI)
        table[36] = Vector {
            handler: lpuart1_trampoline,
        };
        // Vector 40 (NVIC IRQ 24): LPUART5 (debug/control UART)
        table[40] = Vector {
            handler: lpuart5_trampoline,
        };
        // Vector 96 (NVIC IRQ 80): GPIO1_Combined_0_15 (ST7789V TE sync pin)
        table[96] = Vector {
            handler: gpio1_0_15_trampoline,
        };
        // Vector 129 (NVIC IRQ 113): USB_OTG1 HS device
        table[129] = Vector {
            handler: usb_otg1_trampoline,
        };
        // Vector 138 (NVIC IRQ 122): PIT ch0..3 (1 kHz system tick + ADC_ETC trigger)
        table[138] = Vector {
            handler: pit_trampoline,
        };
        table
    }

    #[unsafe(no_mangle)]
    #[unsafe(link_section = ".vector_table")]
    pub static VECTOR_TABLE: [Vector; VECTOR_TABLE_LEN] = build_vector_table();

    #[unsafe(no_mangle)]
    #[unsafe(naked)]
    #[unsafe(link_section = ".text.Reset_Handler")]
    pub unsafe extern "C" fn Reset_Handler() -> ! {
        // Mask interrupts, point VTOR immediately at ITCM VECTOR_TABLE, clear BASEPRI/FAULTMASK,
        // clear any residual NVIC enables/pendings from the bootloader, and set MSP to top of DTCM.
        core::arch::naked_asm!(
            "cpsid i",
            "ldr r0, =_stack_start",
            "msr msp, r0",
            "movs r0, #0",
            "msr control, r0",
            "msr basepri, r0",
            "cpsie f",
            "ldr r1, =0xE000ED08",
            "ldr r2, =VECTOR_TABLE",
            "str r2, [r1]",
            "dsb sy",
            "isb sy",
            "ldr r1, =0xE000E180",
            "ldr r2, =0xE000E280",
            "mvn r3, #0",
            "movs r0, #8",
            "1:",
            "subs r0, #1",
            "str r3, [r1, r0, lsl #2]",
            "str r3, [r2, r0, lsl #2]",
            "bne 1b",
            "dsb sy",
            "isb sy",
            "bl {reset_init}",
            ".ltorg",
            reset_init = sym reset_init,
        );
    }

    static BOOT_PREV_LPGPR: AtomicU32 = AtomicU32::new(0);
    static BOOT_SRSR: AtomicU32 = AtomicU32::new(0);
    static BOOT_ENTRY_FLAGS: AtomicU32 = AtomicU32::new(0);

    #[unsafe(link_section = ".text.Reset_Handler")]
    unsafe extern "C" fn reset_init() -> ! {
        unsafe {
            let (prev_lpgpr, srsr, entry_flags) = clocks::read_prev_boot_diag();
            if (entry_flags & 0x06) != 0 && prev_lpgpr != 0xB0C1_EAF0 {
                clocks::boot_stage_mark(0x0E, srsr as u16);
                clocks::sanitize_dirty_bootloader_jump();
                clocks::clean_soc_reset_after_bootloader();
            }
            clocks::boot_stage_mark(0x01, srsr as u16);
            clocks::sanitize_dirty_bootloader_jump();
            clocks::boot_stage_mark(0x02, srsr as u16);
            hal::system_init(&raw const VECTOR_TABLE as u32);
            clocks::boot_stage_mark(0x03, srsr as u16);
            clocks::configure_clocks();
            clocks::boot_stage_mark(0x04, srsr as u16);

            // Reload Region 0x62 SDRAM segment (`s2` -> `0x8000_0000`) directly from SPI NOR in ITCM
            // while L1 caches are still OFF so physical SDRAM matches flash byte-for-byte with zero
            // cache write-back or speculative I-Cache prefetch hazards on warm bootloader jumps.
            let qe_code = flexspi::reload_sdram_app_from_nor();

            hal::enable_l1_caches();

            // Zero .bss in DTCM and .ocram_bss in 512 KiB OCRAM2.
            let mut bss = &raw mut __sbss;
            let ebss = &raw mut __ebss;
            while bss < ebss {
                write_volatile(bss, 0);
                bss = bss.add(1);
            }

            let mut odma = &raw mut __socram_dma;
            let eodma = &raw mut __eocram_dma;
            while odma < eodma {
                write_volatile(odma, 0);
                odma = odma.add(1);
            }

            let mut obss = &raw mut __socram_bss;
            let eobss = &raw mut __eocram_bss;
            while obss < eobss {
                write_volatile(obss, 0);
                obss = obss.add(1);
            }

            let mut sbss = &raw mut __ssdram_bss;
            let esbss = &raw mut __esdram_bss;
            while sbss < esbss {
                write_volatile(sbss, 0);
                sbss = sbss.add(1);
            }

            // Copy .data from SDRAM/XIP to DTCM.
            let mut data = &raw mut __sdata;
            let edata = &raw mut __edata;
            let mut src = &raw const __sidata;
            while data < edata {
                write_volatile(data, read_volatile(src));
                data = data.add(1);
                src = src.add(1);
            }
            FLASH_QE_STATE.store(qe_code, core::sync::atomic::Ordering::Relaxed);
            BOOT_PREV_LPGPR.store(prev_lpgpr, Ordering::Relaxed);
            BOOT_SRSR.store(srsr, Ordering::Relaxed);
            BOOT_ENTRY_FLAGS.store(entry_flags, Ordering::Relaxed);
            clocks::boot_stage_mark(0x05, srsr as u16);

            firmware_main()
        }
    }

    static LCD_READY: core::sync::atomic::AtomicBool = core::sync::atomic::AtomicBool::new(false);

    #[unsafe(link_section = ".rodata.itcm")]
    static SR_ALL_OFF: [u8; 1] = [0xFF];

    #[unsafe(link_section = ".rodata.itcm")]
    static SR_FS_RED: [u8; 1] = [!(controls_uart::LED_FS_A_R | controls_uart::LED_FS_B_R)];

    #[inline(always)]
    fn write_hex32(dst: &mut [u8], val: u32) {
        let mut i = 0;
        while i < 8 && i < dst.len() {
            let nib = ((val >> (28 - i * 4)) & 0xF) as u8;
            dst[i] = if nib < 10 { b'0' + nib } else { b'A' + (nib - 10) };
            i += 1;
        }
    }

    #[unsafe(no_mangle)]
    #[unsafe(naked)]
    #[unsafe(link_section = ".text.Default_Handler")]
    pub unsafe extern "C" fn Default_Handler() -> ! {
        core::arch::naked_asm!(
            "tst lr, #4",
            "ite eq",
            "mrseq r0, msp",
            "mrsne r0, psp",
            "b {inner}",
            inner = sym default_handler_inner,
        );
    }

    const CRASH_MAILBOX_ADDR: usize = 0x2027_FF00;
    const CRASH_LOOP_ADDR: usize = 0x2027_FF80;
    const CRASH_LOOP_MAGIC: u32 = 0x4C4F_4F50;

    #[inline(always)]
    #[unsafe(link_section = ".text.Default_Handler")]
    unsafe fn clean_dcache_line_itcm(addr: u32) {
        unsafe {
            write_volatile(0xE000_EF68 as *mut u32, addr & !31);
            hal::dsb();
        }
    }

    #[inline(always)]
    #[unsafe(link_section = ".text.Default_Handler")]
    fn fault_crc32_ieee(data: &[u8]) -> u32 {
        let mut crc = 0xFFFF_FFFFu32;
        let mut i = 0usize;
        while i < data.len() {
            crc ^= data[i] as u32;
            let mut bit = 0;
            while bit < 8 {
                if (crc & 1) != 0 {
                    crc = (crc >> 1) ^ 0xEDB8_8320;
                } else {
                    crc >>= 1;
                }
                bit += 1;
            }
            i += 1;
        }
        !crc
    }

    #[inline(always)]
    #[unsafe(link_section = ".text.Default_Handler")]
    fn fault_write_u32(dst: &mut [u8], off: usize, val: u32) {
        let b = val.to_le_bytes();
        dst[off] = b[0];
        dst[off + 1] = b[1];
        dst[off + 2] = b[2];
        dst[off + 3] = b[3];
    }

    #[unsafe(link_section = ".text.Default_Handler")]
    unsafe extern "C" fn default_handler_inner(frame: *const u32) -> ! {
        unsafe {
            // Mask interrupts and immediately halt SAI1 eDMA channels so audio stops glitching.
            core::arch::asm!("cpsid i", options(nomem, nostack));
            write_volatile(0x400E_801A as *mut u8, 10);
            write_volatile(0x400E_801A as *mut u8, 26);
            hal::dsb();

            let prev_stage = clocks::read_boot_stage();
            let uptime = TICK_MS.load(Ordering::Relaxed);
            let icsr = read_volatile(0xE000_ED04 as *const u32);
            let vec = icsr & 0x1FF;
            let cfsr = read_volatile(0xE000_ED28 as *const u32);
            let hfsr = read_volatile(0xE000_ED2C as *const u32);
            let mmfar = read_volatile(0xE000_ED34 as *const u32);
            let bfar = read_volatile(0xE000_ED38 as *const u32);

            let frame_addr = frame as usize;
            let frame_ok = (frame_addr & 3) == 0 && (0x2000_0000..=0x2000_7FE0).contains(&frame_addr);
            let (r0, r1, lr, pc, xpsr) = if frame_ok {
                (
                    read_volatile(frame.add(0)),
                    read_volatile(frame.add(1)),
                    read_volatile(frame.add(5)),
                    read_volatile(frame.add(6)),
                    read_volatile(frame.add(7)),
                )
            } else {
                (0, 0, 0, 0, 0)
            };

            let lp = CRASH_LOOP_ADDR as *mut u32;
            let lp_magic = read_volatile(lp);
            let lp_prev = read_volatile(lp.add(1));
            let lp_chk = read_volatile(lp.add(3));
            let loop_cnt: u8 = if lp_magic == CRASH_LOOP_MAGIC
                && lp_chk == (CRASH_LOOP_MAGIC ^ lp_prev)
                && uptime < 15_000
            {
                (lp_prev as u8).saturating_add(1)
            } else {
                1
            };
            write_volatile(lp, CRASH_LOOP_MAGIC);
            write_volatile(lp.add(1), loop_cnt as u32);
            write_volatile(lp.add(2), uptime);
            write_volatile(lp.add(3), CRASH_LOOP_MAGIC ^ (loop_cnt as u32));
            clean_dcache_line_itcm(CRASH_LOOP_ADDR as u32);

            let lcd_ready = LCD_READY.load(core::sync::atomic::Ordering::Acquire);
            let mut flags = u8::from(lcd_ready) * opengp150_core::FAULT_FLAG_LCD_READY;
            if loop_cnt < 3 {
                flags |= opengp150_core::FAULT_FLAG_AUTO_REBOOT;
            } else {
                flags |= opengp150_core::FAULT_FLAG_BOOT_LOOP_DFU;
            }

            let mut dump = [0u8; opengp150_core::FAULT_DUMP_WIRE_LEN];
            dump[0..4].copy_from_slice(&opengp150_core::FAULT_DUMP_MAGIC);
            dump[4] = opengp150_core::FAULT_DUMP_VERSION;
            dump[5] = vec.min(255) as u8;
            dump[6] = flags;
            dump[7] = loop_cnt;
            fault_write_u32(&mut dump, 8, pc);
            fault_write_u32(&mut dump, 12, lr);
            fault_write_u32(&mut dump, 16, frame_addr as u32);
            fault_write_u32(&mut dump, 20, cfsr);
            fault_write_u32(&mut dump, 24, hfsr);
            fault_write_u32(&mut dump, 28, bfar);
            fault_write_u32(&mut dump, 32, mmfar);
            fault_write_u32(&mut dump, 36, xpsr);
            fault_write_u32(&mut dump, 40, r0);
            fault_write_u32(&mut dump, 44, r1);
            fault_write_u32(&mut dump, 48, prev_stage);
            fault_write_u32(&mut dump, 52, uptime);
            fault_write_u32(&mut dump, 56, opengp150_core::FW_BUILD_ID);
            let crc = fault_crc32_ieee(&dump[0..60]);
            fault_write_u32(&mut dump, 60, crc);

            let mb = CRASH_MAILBOX_ADDR as *mut u8;
            let mut i = 0usize;
            while i < dump.len() {
                write_volatile(mb.add(i), dump[i]);
                i += 1;
            }
            clean_dcache_line_itcm(CRASH_MAILBOX_ADDR as u32);
            clean_dcache_line_itcm((CRASH_MAILBOX_ADDR + 32) as u32);
            clean_dcache_line_itcm((CRASH_MAILBOX_ADDR + 64) as u32);

            clocks::boot_fault_mark(vec, pc);
            if lcd_ready {
                let mut line1 = *b"FAULT VEC=000 PC=00000000";
                line1[10] = b'0' + ((vec / 100) % 10) as u8;
                line1[11] = b'0' + ((vec / 10) % 10) as u8;
                line1[12] = b'0' + (vec % 10) as u8;
                write_hex32(&mut line1[17..25], pc);

                let mut line2 = *b"CF=00000000 HF=00000000";
                write_hex32(&mut line2[3..11], cfsr);
                write_hex32(&mut line2[15..23], hfsr);

                let mut line3 = *b"BF=00000000 LR=00000000";
                write_hex32(&mut line3[3..11], bfar);
                write_hex32(&mut line3[15..23], lr);

                let line4: &[u8] = if loop_cnt < 3 {
                    b"LOGGED! AUTO-RESTART..."
                } else {
                    b"3x FAULT -> DFU MODE"
                };

                lpspi::lcd_draw_rect(0, 56, lpspi::LCD_WIDTH, 114, 0xF800);
                lpspi::lcd_draw_bytes(8, 60, &line1, 0xFFFF, 0xF800, 2);
                lpspi::lcd_draw_bytes(8, 86, &line2, 0xFFFF, 0xF800, 2);
                lpspi::lcd_draw_bytes(8, 112, &line3, 0xFFFF, 0xF800, 2);
                lpspi::lcd_draw_bytes(8, 140, line4, 0xFFE0, 0xF800, 2);
            }
            // Brief red LED warning (~1.2 s: 3 quick blinks) before auto-restart / DFU fallback.
            let mut sr = [0u8; 1];
            let mut blinks = 0u32;
            while blinks < 3 {
                controls_uart::shift_reg_exchange(&SR_FS_RED, &mut sr);
                let mut d = 0u32;
                while d < 800_000u32 {
                    core::hint::spin_loop();
                    d += 1;
                }
                controls_uart::shift_reg_exchange(&SR_ALL_OFF, &mut sr);
                d = 0;
                while d < 800_000u32 {
                    core::hint::spin_loop();
                    d += 1;
                }
                blinks += 1;
            }
            if loop_cnt < 3 {
                clocks::system_reset_into_app_preserving_fault();
            } else {
                clocks::reboot_to_bootloader();
            }
        }
    }

    #[unsafe(no_mangle)]
    #[unsafe(link_section = ".text.itcm_irq")]
    pub unsafe extern "C" fn LPUART1_IRQHandler() {
        unsafe {
            controls_uart::handle_lpuart1_irq();
            hal::dsb();
        }
    }

    #[unsafe(no_mangle)]
    #[unsafe(link_section = ".text.itcm_irq")]
    pub unsafe extern "C" fn LPUART5_IRQHandler() {
        unsafe {
            controls_uart::handle_lpuart5_irq();
            hal::dsb();
        }
    }

    #[unsafe(no_mangle)]
    #[unsafe(link_section = ".text.itcm_irq")]
    pub unsafe extern "C" fn GPIO1_0_15_IRQHandler() {
        unsafe {
            let isr = hal::mmio_read32(hal::GPIO1_BASE + 0x18);
            if isr != 0 {
                hal::mmio_write32(hal::GPIO1_BASE + 0x18, isr);
            }
            TE_FRAMES.fetch_add(1, Ordering::Relaxed);
            lpspi::notify_te_irq();
            hal::dsb();
        }
    }

    #[unsafe(no_mangle)]
    #[unsafe(link_section = ".text.itcm_irq")]
    pub unsafe extern "C" fn USB_OTG1_IRQHandler() {
        unsafe {
            usb1::handle_irq();
            hal::dsb();
        }
    }

    #[unsafe(no_mangle)]
    #[unsafe(link_section = ".text.itcm_irq")]
    pub unsafe extern "C" fn DMA8_DMA24_IRQHandler() {
        unsafe {
            lpspi::handle_lpspi1_dma_irq();
            hal::dsb();
        }
    }

    #[inline(always)]
    fn soft_limit_dac(x: f32) -> f32 {
        if !x.is_finite() {
            return 0.0;
        }
        let ax = x.abs();
        if ax <= 0.966 {
            return x;
        }
        let excess = ((ax - 0.966) * (1.0 / 0.034)).clamp(0.0, 6.0);
        // Fast Pade tanh on [0..6]: smoothly saturates to 0.9999 without digital wrap-around.
        let e2 = excess * excess;
        let t = (excess * (27.0 + e2) / (27.0 + 9.0 * e2)).min(0.997);
        let mag = 0.966 + 0.0339 * t;
        if x < 0.0 { -mag } else { mag }
    }

    static AUDIO_OVERRUN_SKIP: core::sync::atomic::AtomicU8 = core::sync::atomic::AtomicU8::new(0);
    static AUDIO_OVERRUN_STREAK: core::sync::atomic::AtomicU8 = core::sync::atomic::AtomicU8::new(0);
    static AUDIO_OVERRUN_COUNT: core::sync::atomic::AtomicU32 = core::sync::atomic::AtomicU32::new(0);
    static AUDIO_WINDOW_PEAK_CYC: AtomicU32 = AtomicU32::new(0);
    static AUDIO_LAST_OVERRUN_MS: AtomicU32 = AtomicU32::new(0);
    static AUDIO_HAD_OVERRUN: AtomicBool = AtomicBool::new(false);
    static AUDIO_RESYNC_REQ: AtomicBool = AtomicBool::new(false);
    static CPU_METER_RESEED: AtomicBool = AtomicBool::new(false);
    static PENDING_SCENE_IDX: AtomicU8 = AtomicU8::new(0xFF);
    static SCENE_NEED_ASSET_SYNC: AtomicBool = AtomicBool::new(false);
    static SCENE_UI_DIRTY: AtomicBool = AtomicBool::new(false);
    /// Lock-free 3-state audio switch machine:
    /// `0 = Running`, `1 = FadingOut` (384 smp), `2 = MutedLoading` (ISR outputs 0s, never touches `FW_NODE`),
    /// `3 = FadingIn` (384 smp).
    const SW_RUNNING: u8 = 0;
    const SW_FADING_OUT: u8 = 1;
    const SW_MUTED_LOADING: u8 = 2;
    const SW_FADING_IN: u8 = 3;
    const SW_FADE_SAMPLES: u16 = 384; // 8.0 ms @ 48 kHz (6 audio blocks)
    static SWITCH_STATE: AtomicU8 = AtomicU8::new(SW_RUNNING);
    static SWITCH_FADE_POS: core::sync::atomic::AtomicU16 = core::sync::atomic::AtomicU16::new(0);
    static MUTED_ZERO_BLOCKS: AtomicU32 = AtomicU32::new(0);
    static ISR_ALIVE_BLOCKS: AtomicU32 = AtomicU32::new(0);
    static BT_ALIGNER: StaticCell<opengp150_core::bt_proto::BtStereoAligner> =
        StaticCell::new(opengp150_core::bt_proto::BtStereoAligner::new());
    #[unsafe(link_section = ".ocram_bss")]
    static DRUM_ENGINE: StaticCell<opengp150_core::drums::DrumEngine> =
        StaticCell::new(opengp150_core::drums::DrumEngine::new());
    static DRUM_STATE_PACKED: AtomicU32 = AtomicU32::new(0);
    static BT_CORR_PACKED: AtomicU32 = AtomicU32::new(0);
    static BT_GAIN_BITS: AtomicU32 = AtomicU32::new(0);
    static USB_PB_GAIN_BITS: AtomicU32 = AtomicU32::new(0);
    /// Maps `GlobalSettings.usb_rec_vol` (`0..=100`) to USB capture gain:
    /// `0` = mute, `80` = `1.0` (`0 dB` studio unity), `100` = `2.0` (`+6 dB` boost for quiet cleans).
    #[inline]
    fn usb_rec_vol_to_gain(vol: u8) -> f32 {
        let v = vol.min(100);
        if v == 0 {
            0.0
        } else if v <= 80 {
            (v as f32) * (1.0 / 80.0)
        } else {
            1.0 + ((v - 80) as f32) * 0.05
        }
    }

    static USB_REC_GAIN_BITS: AtomicU32 = AtomicU32::new(0);
    static ADC_INPUT_MODE_ATOM: AtomicU8 = AtomicU8::new(0);
    static USB_LOOP_MODE: AtomicBool = AtomicBool::new(false);
    static USB_LOOP_STATUS: AtomicU8 = AtomicU8::new(0);
    // Audio DMA ISR is the only owner of the transition state.
    static USB_LOOP_OUTPUT: StaticCell<UsbLoopOutput> = StaticCell::new(UsbLoopOutput::new());
    static TRRS_MIC: StaticCell<opengp150_core::dsp::TrrsMicProcessor> =
        StaticCell::new(opengp150_core::dsp::TrrsMicProcessor::new());

    #[repr(C, align(32))]
    struct DmaIsrScratch {
        dry_l: [f32; AUDIO_BLOCK_SAMPLES],
        bt_l: [f32; AUDIO_BLOCK_SAMPLES],
        bt_r: [f32; AUDIO_BLOCK_SAMPLES],
        usb_playback: [[f32; AUDIO_BLOCK_SAMPLES]; 2],
        mic_l: [f32; AUDIO_BLOCK_SAMPLES],
        mic_r: [f32; AUDIO_BLOCK_SAMPLES],
        l_blk: [f32; AUDIO_BLOCK_SAMPLES],
        r_blk: [f32; AUDIO_BLOCK_SAMPLES],
        loop_send: [[f32; AUDIO_BLOCK_SAMPLES]; 2],
    }

    impl DmaIsrScratch {
        const fn new() -> Self {
            Self {
                dry_l: [0.0; AUDIO_BLOCK_SAMPLES],
                bt_l: [0.0; AUDIO_BLOCK_SAMPLES],
                bt_r: [0.0; AUDIO_BLOCK_SAMPLES],
                usb_playback: [[0.0; AUDIO_BLOCK_SAMPLES]; 2],
                mic_l: [0.0; AUDIO_BLOCK_SAMPLES],
                mic_r: [0.0; AUDIO_BLOCK_SAMPLES],
                l_blk: [0.0; AUDIO_BLOCK_SAMPLES],
                r_blk: [0.0; AUDIO_BLOCK_SAMPLES],
                loop_send: [[0.0; AUDIO_BLOCK_SAMPLES]; 2],
            }
        }
    }

    // Audio DMA ISR is non-reentrant and is the sole owner of these DTCM scratch buffers.
    static DMA_ISR_SCRATCH: StaticCell<DmaIsrScratch> = StaticCell::new(DmaIsrScratch::new());

    static OUT_TRIM_BITS: AtomicU32 = AtomicU32::new(0x3D99_999A); // 0.075f32 (vol=6/80)

    struct UsbLoopOutput {
        status: u8,
        settled_blocks: u8,
        stream_epoch: u32,
        last: [f32; 2],
    }

    impl UsbLoopOutput {
        const fn new() -> Self {
            Self { status: 0, settled_blocks: 0, stream_epoch: 0, last: [0.0; 2] }
        }

        fn render(&mut self, status: u8, left: &mut [f32], right: &mut [f32]) {
            let mute = matches!(status, 1 | 3 | 4);
            let was_muted = matches!(self.status, 1 | 3 | 4);
            let fade = (status != self.status) && (mute || was_muted || status == 2 || self.status == 2);
            if mute {
                left.fill(0.0);
                right.fill(0.0);
            }
            if fade {
                for (i, (l, r)) in left.iter_mut().zip(right.iter_mut()).enumerate() {
                    let t = (i + 1) as f32 * (1.0 / AUDIO_BLOCK_SAMPLES as f32);
                    *l = self.last[0] * (1.0 - t) + *l * t;
                    *r = self.last[1] * (1.0 - t) + *r * t;
                }
            }
            self.last = [left[left.len() - 1], right[right.len() - 1]];
            self.status = status;
            USB_LOOP_STATUS.store(status, Ordering::Relaxed);
        }
    }

    #[inline(never)]
    #[unsafe(link_section = ".text.itcm_irq")]
    unsafe fn dma_isr_muted_loading(
        rx: &[i32],
        tx: &mut [i32],
        rx_half: usize,
        tx_half: usize,
        adc: &mut opengp150_core::dsp::DualAdcInput,
        drum_eng: &mut opengp150_core::drums::DrumEngine,
        drum_cfg: &opengp150_core::DrumState,
    ) {
        const DAC_FULL_SCALE: f32 = 2_147_483_392.0; // 0x7FFF_FF00 exact 24-bit full scale in 32-bit I2S
        const INV_BT_SCALE: f32 = 1.0 / opengp150_core::dsp::FULL_SCALE_24_IN_32;
        unsafe {
            // Keep DualAdcInput DC/gain tracker, UAC2 frames, real-sample drums, AND active BT stereo playback running
            // while NEVER touching `FW_NODE`, so preset/NAM switches never drop drums or Bluetooth audio (`rec == 0`).
            let mut dry_l = [0.0f32; AUDIO_BLOCK_SAMPLES];
            let mut bt_l = [0.0f32; AUDIO_BLOCK_SAMPLES];
            let mut bt_r = [0.0f32; AUDIO_BLOCK_SAMPLES];
            let mut usb_pb_l = [0.0f32; AUDIO_BLOCK_SAMPLES];
            let mut usb_pb_r = [0.0f32; AUDIO_BLOCK_SAMPLES];
            let _ = usb1::uac2_pop_playback(&mut usb_pb_l, &mut usb_pb_r);
            let bt_active = BT_AUDIO_ACTIVE.load(Ordering::Relaxed);
            let bt_aligner = BT_ALIGNER.borrow_mut();
            let adc_mode = ADC_INPUT_MODE_ATOM.load(Ordering::Relaxed);
            for i in 0..AUDIO_BLOCK_SAMPLES {
                let base = rx_half + i * 6;
                dry_l[i] = adc.process_sample_mode(rx[base], rx[base + 3], adc_mode);
                if bt_active {
                    bt_l[i] = (rx[base + 1] as f32) * INV_BT_SCALE;
                    bt_r[i] = (rx[base + 4] as f32) * INV_BT_SCALE;
                }
            }
            let mut drum_l = [0.0f32; AUDIO_BLOCK_SAMPLES];
            let mut drum_r = [0.0f32; AUDIO_BLOCK_SAMPLES];
            drum_eng.process_stereo_block_with_tone(
                &mut drum_l,
                &mut drum_r,
                drum_cfg,
                DRUM_TONE_ATOM.load(Ordering::Relaxed),
            );
            if DRUM_PHONES_ONLY_ATOM.load(Ordering::Relaxed)
                && !HP_PLUGGED_STATE.load(Ordering::Relaxed)
            {
                drum_l.fill(0.0);
                drum_r.fill(0.0);
            }
            if bt_active {
                let (corr, corr_valid) = bt_aligner.process_block(&mut bt_l, &mut bt_r);
                BT_CORR_PACKED.store(
                    u32::from_le_bytes([
                        corr[0] as u8,
                        corr[1] as u8,
                        corr[2] as u8,
                        u8::from(corr_valid),
                    ]),
                    Ordering::Relaxed,
                );
            }
            let out_trim = f32::from_bits(OUT_TRIM_BITS.load(Ordering::Relaxed));
            let bt_raw_gain = if bt_active {
                f32::from_bits(BT_GAIN_BITS.load(Ordering::Relaxed))
            } else {
                0.0
            };
            let loop_mode = USB_LOOP_MODE.load(Ordering::Relaxed);
            let usb_raw_gain = if loop_mode {
                0.0
            } else {
                f32::from_bits(USB_PB_GAIN_BITS.load(Ordering::Relaxed))
            };
            let mut loop_l = [0.0f32; AUDIO_BLOCK_SAMPLES];
            let mut loop_r = [0.0f32; AUDIO_BLOCK_SAMPLES];
            for i in 0..AUDIO_BLOCK_SAMPLES {
                let ml = drum_l[i] + usb_pb_l[i] * usb_raw_gain + bt_l[i] * bt_raw_gain;
                let mr = drum_r[i] + usb_pb_r[i] * usb_raw_gain + bt_r[i] * bt_raw_gain;
                loop_l[i] = ml;
                loop_r[i] = mr;
                tx[tx_half + i * 2] = (soft_limit_dac(ml * out_trim) * DAC_FULL_SCALE) as i32;
                tx[tx_half + i * 2 + 1] = (soft_limit_dac(mr * out_trim) * DAC_FULL_SCALE) as i32;
            }
            let zeros = [0.0f32; AUDIO_BLOCK_SAMPLES];
            let (rec_l, rec_r) = if loop_mode { (&zeros, &zeros) } else { (&loop_l, &loop_r) };
            let rec_gain = f32::from_bits(USB_REC_GAIN_BITS.load(Ordering::Relaxed));
            usb1::uac2_push_capture(&zeros, &zeros, &dry_l, &dry_l, rec_l, rec_r, rec_gain);
            *USB_LOOP_OUTPUT.borrow_mut() = UsbLoopOutput::new();
            USB_LOOP_STATUS.store(0, Ordering::Relaxed);
            TRRS_MIC.borrow_mut().reset();
            MUTED_ZERO_BLOCKS.fetch_add(1, Ordering::Release);
            sai_codec::clear_sai1_errors();
            hal::dsb();
        }
    }

    #[inline(never)]
    #[unsafe(link_section = ".text.itcm_irq")]
    unsafe fn dma_isr_overrun_skip(
        tx: &mut [i32],
        tx_half: usize,
        drum_eng: &mut opengp150_core::drums::DrumEngine,
        drum_cfg: &opengp150_core::DrumState,
    ) {
        const DAC_FULL_SCALE: f32 = 2_147_483_392.0; // 0x7FFF_FF00 exact 24-bit full scale in 32-bit I2S
        unsafe {
            AUDIO_OVERRUN_STREAK.store(0, Ordering::Relaxed);
            AUDIO_LAST_OVERRUN_MS.store(TICK_MS.load(Ordering::Relaxed), Ordering::Relaxed);
            AUDIO_HAD_OVERRUN.store(true, Ordering::Release);
            AUDIO_RESYNC_REQ.store(true, Ordering::Release);
            let mut drum_l = [0.0f32; AUDIO_BLOCK_SAMPLES];
            let mut drum_r = [0.0f32; AUDIO_BLOCK_SAMPLES];
            drum_eng.process_stereo_block_with_tone(
                &mut drum_l,
                &mut drum_r,
                drum_cfg,
                DRUM_TONE_ATOM.load(Ordering::Relaxed),
            );
            if DRUM_PHONES_ONLY_ATOM.load(Ordering::Relaxed)
                && !HP_PLUGGED_STATE.load(Ordering::Relaxed)
            {
                drum_l.fill(0.0);
                drum_r.fill(0.0);
            }
            let out_trim = f32::from_bits(OUT_TRIM_BITS.load(Ordering::Relaxed));
            for i in 0..AUDIO_BLOCK_SAMPLES {
                tx[tx_half + i * 2] = (soft_limit_dac(drum_l[i] * out_trim) * DAC_FULL_SCALE) as i32;
                tx[tx_half + i * 2 + 1] = (soft_limit_dac(drum_r[i] * out_trim) * DAC_FULL_SCALE) as i32;
            }
            let mut dummy_pb_l = [0.0f32; AUDIO_BLOCK_SAMPLES];
            let mut dummy_pb_r = [0.0f32; AUDIO_BLOCK_SAMPLES];
            let _ = usb1::uac2_pop_playback(&mut dummy_pb_l, &mut dummy_pb_r);
            let zeros = [0.0f32; AUDIO_BLOCK_SAMPLES];
            let (rec_l, rec_r) = if USB_LOOP_MODE.load(Ordering::Relaxed) {
                (&zeros, &zeros)
            } else {
                (&drum_l, &drum_r)
            };
            let rec_gain = f32::from_bits(USB_REC_GAIN_BITS.load(Ordering::Relaxed));
            usb1::uac2_push_capture(&zeros, &zeros, &zeros, &zeros, rec_l, rec_r, rec_gain);
            *USB_LOOP_OUTPUT.borrow_mut() = UsbLoopOutput::new();
            USB_LOOP_STATUS.store(0, Ordering::Relaxed);
            TRRS_MIC.borrow_mut().reset();
            sai_codec::clear_sai1_errors();
            hal::dsb();
        }
    }

    #[inline(never)]
    #[unsafe(link_section = ".text.itcm_irq")]
    #[allow(clippy::too_many_arguments)]
    unsafe fn dma_isr_mix_and_output(
        node: &mut FwNode,
        drum_eng: &mut opengp150_core::drums::DrumEngine,
        drum_cfg: &opengp150_core::DrumState,
        tx: &mut [i32],
        tx_half: usize,
        dry_l: &[f32; AUDIO_BLOCK_SAMPLES],
        wet_l: &[f32; AUDIO_BLOCK_SAMPLES],
        wet_r: &[f32; AUDIO_BLOCK_SAMPLES],
        bt_l: &[f32; AUDIO_BLOCK_SAMPLES],
        bt_r: &[f32; AUDIO_BLOCK_SAMPLES],
        usb_pb_l: &[f32; AUDIO_BLOCK_SAMPLES],
        usb_pb_r: &[f32; AUDIO_BLOCK_SAMPLES],
        mic_has_audio: bool,
        mic_l: &[f32; AUDIO_BLOCK_SAMPLES],
        mic_r: &[f32; AUDIO_BLOCK_SAMPLES],
        bt_gain: f32,
        usb_pb_gain: f32,
        out_trim: f32,
        usb_mode: u8,
        loop_send: Option<&[[f32; AUDIO_BLOCK_SAMPLES]; 2]>,
    ) -> bool {
        const DAC_FULL_SCALE: f32 = 2_147_483_392.0; // 0x7FFF_FF00 exact 24-bit full scale in 32-bit I2S
        let drum_active = (drum_cfg.enabled && drum_cfg.volume > 0) || !drum_eng.is_idle();
        let mut drum_l = [0.0f32; AUDIO_BLOCK_SAMPLES];
        let mut drum_r = [0.0f32; AUDIO_BLOCK_SAMPLES];
        if drum_active {
            DRUM_TONE_ATOM.store(node.global.drum_tone, Ordering::Relaxed);
            DRUM_PHONES_ONLY_ATOM.store(node.global.drum_phones_only, Ordering::Relaxed);
            let hit_bar = drum_eng.process_stereo_block_with_tone(
                &mut drum_l,
                &mut drum_r,
                drum_cfg,
                node.global.drum_tone,
            );
            if hit_bar && (node.looper.pending_rec_sync || node.looper.pending_play_sync) {
                node.looper_on_drum_bar_downbeat();
            }
            if node.global.drum_phones_only && !HP_PLUGGED_STATE.load(Ordering::Relaxed) {
                drum_l.fill(0.0);
                drum_r.fill(0.0);
            }
        }
        let mic_route = opengp150_core::dsp::trrs_mic_routing(node.global.trrs_mic_route, usb_mode);
        let mic_to_dac = mic_has_audio && mic_route.mix_to_dac;
        let main_out_mode = node.global.main_out_mode.min(2);
        let mut mix_l_blk = [0.0f32; AUDIO_BLOCK_SAMPLES];
        let mut mix_r_blk = [0.0f32; AUDIO_BLOCK_SAMPLES];
        let mut pre_clip = false;
        if !drum_active && usb_pb_gain == 0.0 && bt_gain == 0.0 && !mic_to_dac {
            for i in 0..AUDIO_BLOCK_SAMPLES {
                let mut mix_l = wet_l[i];
                let mut mix_r = wet_r[i];
                if main_out_mode == 1 {
                    let m = 0.5 * (mix_l + mix_r);
                    mix_l = m;
                    mix_r = m;
                } else if main_out_mode == 2 {
                    mix_r = mix_l;
                }
                mix_l_blk[i] = mix_l;
                mix_r_blk[i] = mix_r;
                if mix_l.abs() >= 0.96 || mix_r.abs() >= 0.96 {
                    pre_clip = true;
                }
                tx[tx_half + i * 2] = (soft_limit_dac(mix_l * out_trim) * DAC_FULL_SCALE) as i32;
                tx[tx_half + i * 2 + 1] = (soft_limit_dac(mix_r * out_trim) * DAC_FULL_SCALE) as i32;
            }
        } else {
            for i in 0..AUDIO_BLOCK_SAMPLES {
                // Evaluate output clip strictly on guitar/FX bus BEFORE summing Drum Machine / aux!
                let mut gtr_l = wet_l[i];
                let mut gtr_r = wet_r[i];
                if main_out_mode == 1 {
                    let m = 0.5 * (gtr_l + gtr_r);
                    gtr_l = m;
                    gtr_r = m;
                } else if main_out_mode == 2 {
                    gtr_r = gtr_l;
                }
                if gtr_l.abs() >= 0.96 || gtr_r.abs() >= 0.96 {
                    pre_clip = true;
                }
                let ml_extra = if mic_to_dac { mic_l[i] } else { 0.0 };
                let mr_extra = if mic_to_dac { mic_r[i] } else { 0.0 };
                let mut mix_l = wet_l[i]
                    + drum_l[i]
                    + usb_pb_l[i] * usb_pb_gain
                    + bt_l[i] * bt_gain
                    + ml_extra;
                let mut mix_r = wet_r[i]
                    + drum_r[i]
                    + usb_pb_r[i] * usb_pb_gain
                    + bt_r[i] * bt_gain
                    + mr_extra;
                if main_out_mode == 1 {
                    let m = 0.5 * (mix_l + mix_r);
                    mix_l = m;
                    mix_r = m;
                } else if main_out_mode == 2 {
                    mix_r = mix_l;
                }
                mix_l_blk[i] = mix_l;
                mix_r_blk[i] = mix_r;
                tx[tx_half + i * 2] = (soft_limit_dac(mix_l * out_trim) * DAC_FULL_SCALE) as i32;
                tx[tx_half + i * 2 + 1] = (soft_limit_dac(mix_r * out_trim) * DAC_FULL_SCALE) as i32;
            }
        }
        let usb_rec_gain = usb_rec_vol_to_gain(node.global.usb_rec_vol);
        USB_REC_GAIN_BITS.store(usb_rec_gain.to_bits(), Ordering::Relaxed);
        if usb1::uac2_in_active() {
            if let Some(send) = loop_send {
                // In USB FX Loop mode, NEVER touch `send` (Ch 1-2 loop send).
                let (c34_l, c34_r): (&[f32], &[f32]) = if mic_has_audio && mic_route.replace_usb_ch34 {
                    (mic_l, mic_r)
                } else {
                    (dry_l, dry_l)
                };
                if mic_has_audio && mic_route.usb_ch56_needs_separate_mix(false) {
                    let mut c56_l = [0.0f32; AUDIO_BLOCK_SAMPLES];
                    let mut c56_r = [0.0f32; AUDIO_BLOCK_SAMPLES];
                    for i in 0..AUDIO_BLOCK_SAMPLES {
                        c56_l[i] = (wet_l[i] + mic_l[i]).clamp(-1.0, 1.0);
                        c56_r[i] = (wet_r[i] + mic_r[i]).clamp(-1.0, 1.0);
                    }
                    usb1::uac2_push_loop_capture(send, [c34_l, c34_r, &c56_l, &c56_r], usb_rec_gain);
                } else {
                    usb1::uac2_push_loop_capture(send, [c34_l, c34_r, wet_l, wet_r], usb_rec_gain);
                }
            } else {
                let (base12_l, base12_r): (&[f32], &[f32]) = if usb_mode == 1 {
                    (dry_l, dry_l)
                } else {
                    (wet_l, wet_r)
                };
                let (c34_l, c34_r): (&[f32], &[f32]) = if mic_has_audio && mic_route.replace_usb_ch34 {
                    (mic_l, mic_r)
                } else {
                    (dry_l, dry_l)
                };
                let mix12 = mic_has_audio && mic_route.mix_to_usb_ch12;
                let mix56 = mic_has_audio && mic_route.usb_ch56_needs_separate_mix(true);
                if !mix12 && !mix56 {
                    usb1::uac2_push_capture(base12_l, base12_r, c34_l, c34_r, &mix_l_blk, &mix_r_blk, usb_rec_gain);
                } else {
                    let mut c12_l = [0.0f32; AUDIO_BLOCK_SAMPLES];
                    let mut c12_r = [0.0f32; AUDIO_BLOCK_SAMPLES];
                    let mut c56_l = [0.0f32; AUDIO_BLOCK_SAMPLES];
                    let mut c56_r = [0.0f32; AUDIO_BLOCK_SAMPLES];
                    if mix12 {
                        for i in 0..AUDIO_BLOCK_SAMPLES {
                            c12_l[i] = (base12_l[i] + mic_l[i]).clamp(-1.0, 1.0);
                            c12_r[i] = (base12_r[i] + mic_r[i]).clamp(-1.0, 1.0);
                        }
                    }
                    if mix56 {
                        for i in 0..AUDIO_BLOCK_SAMPLES {
                            c56_l[i] = (mix_l_blk[i] + mic_l[i]).clamp(-1.0, 1.0);
                            c56_r[i] = (mix_r_blk[i] + mic_r[i]).clamp(-1.0, 1.0);
                        }
                    }
                    let out12_l: &[f32] = if mix12 { &c12_l } else { base12_l };
                    let out12_r: &[f32] = if mix12 { &c12_r } else { base12_r };
                    let out56_l: &[f32] = if mix56 { &c56_l } else { &mix_l_blk };
                    let out56_r: &[f32] = if mix56 { &c56_r } else { &mix_r_blk };
                    usb1::uac2_push_capture(out12_l, out12_r, c34_l, c34_r, out56_l, out56_r, usb_rec_gain);
                }
            }
        }
        pre_clip
    }

    #[unsafe(no_mangle)]
    #[unsafe(link_section = ".text.itcm_irq")]
    pub unsafe extern "C" fn DMA10_DMA26_IRQHandler() {
        const INV_BT_SCALE: f32 = 1.0 / opengp150_core::dsp::FULL_SCALE_24_IN_32;
        const HALF_TX_WORDS: usize = DMA_TX_WORDS / 2;
        const HALF_RX_WORDS: usize = DMA_RX_WORDS / 2;
        unsafe {
            let cyc_start = hal::dwt_cyccnt();
            ISR_ALIVE_BLOCKS.fetch_add(1, Ordering::Relaxed);
            edma::clear_interrupt(sai_codec::SAI1_RX_EDMA_CH);
            edma::clear_interrupt(sai_codec::SAI1_TX_EDMA_CH);
            hal::dsb();
            let sw_state = SWITCH_STATE.load(Ordering::Acquire);
            if sai_codec::clear_sai1_errors_if_set() && sw_state == SW_RUNNING {
                AUDIO_RESYNC_REQ.store(true, Ordering::Release);
                AUDIO_LAST_OVERRUN_MS.store(TICK_MS.load(Ordering::Relaxed), Ordering::Relaxed);
                AUDIO_HAD_OVERRUN.store(true, Ordering::Release);
            }
            let rx_citer = edma::channel_citer(sai_codec::SAI1_RX_EDMA_CH);
            let tx_citer = edma::channel_citer(sai_codec::SAI1_TX_EDMA_CH);
            let rx_half = if rx_citer <= HALF_RX_WORDS as u16 { 0 } else { HALF_RX_WORDS };
            let tx_half = if tx_citer <= HALF_TX_WORDS as u16 { 0 } else { HALF_TX_WORDS };

            let tx = DMA_TX_BUF.borrow_mut();
            let adc = DUAL_ADC.borrow_mut();
            let rx = DMA_RX_BUF.borrow_mut();

            let drum_cfg = opengp150_core::DrumState::unpack_u32(
                DRUM_STATE_PACKED.load(Ordering::Acquire),
            );
            let drum_eng = DRUM_ENGINE.borrow_mut();

            if sw_state == SW_MUTED_LOADING {
                dma_isr_muted_loading(rx, tx, rx_half, tx_half, adc, drum_eng, &drum_cfg);
                return;
            }
            let skip = AUDIO_OVERRUN_SKIP.load(Ordering::Relaxed);
            if skip > 0 {
                AUDIO_OVERRUN_SKIP.store(skip - 1, Ordering::Relaxed);
                dma_isr_overrun_skip(tx, tx_half, drum_eng, &drum_cfg);
                return;
            }

            let node = FW_NODE.borrow_mut();
            let bt_aligner = BT_ALIGNER.borrow_mut();
            let DmaIsrScratch {
                dry_l,
                bt_l,
                bt_r,
                usb_playback,
                mic_l,
                mic_r,
                l_blk,
                r_blk,
                loop_send,
            } = DMA_ISR_SCRATCH.borrow_mut();

            let usb_mode = node.global.usb_mode;
            let loop_mode = usb_mode == opengp150_core::USB_MODE_FX_LOOP;
            let loop_output = USB_LOOP_OUTPUT.borrow_mut();
            if USB_LOOP_MODE.swap(loop_mode, Ordering::Relaxed) != loop_mode {
                usb1::uac2_reset_loop_queues();
                loop_output.settled_blocks = 0;
            }
            usb_playback[0].fill(0.0);
            usb_playback[1].fill(0.0);
            let [usb_pb_l, usb_pb_r] = usb_playback;
            let usb_out_on = usb1::uac2_out_active();
            let (usb_popped, return_ready) = if loop_mode {
                (0, usb1::uac2_pop_loop_return(usb_pb_l, usb_pb_r))
            } else if usb_out_on {
                (usb1::uac2_pop_playback(usb_pb_l, usb_pb_r), false)
            } else {
                (0, false)
            };

            let bt_active = BT_AUDIO_ACTIVE.load(Ordering::Relaxed);
            let read_aux_pk = node.global.hp_mode != 0;
            let adc_mode = node.global.adc_input_mode;
            let mut bt_blk_pk = 0.0f32;
            let mut aux_blk_pk = 0.0f32;
            if !bt_active && !read_aux_pk {
                adc.process_block_sai6_mode(&rx[rx_half..rx_half + AUDIO_BLOCK_SAMPLES * 6], dry_l, adc_mode);
            } else {
                adc.raw_adc_block_peak = 0.0;
                for i in 0..AUDIO_BLOCK_SAMPLES {
                    // SAI1 3-line FCOMB=2 RX frame layout (verified from stock V1.1.1 PendSV `0x1e5aa..0x1e5f0`):
                    // - DATA00 (L0=0, R0=3): ES7243E Guitar dual-gain ADC (Left=0dB, Right=+20dB)
                    // - DATA01 (L1=1, R1=4): JieLi (U12) Bluetooth Audio stereo I2S stream
                    // - DATA02 (L2=2, R2=5): TRRS Headset Mic / AUX input
                    let base = rx_half + i * 6;
                    dry_l[i] = adc.process_sample_mode(rx[base], rx[base + 3], adc_mode);
                    if bt_active {
                        let bl = (rx[base + 1] as f32) * INV_BT_SCALE;
                        let br = (rx[base + 4] as f32) * INV_BT_SCALE;
                        bt_l[i] = bl;
                        bt_r[i] = br;
                        bt_blk_pk = bt_blk_pk.max(bl.abs().max(br.abs()));
                    }
                    if read_aux_pk {
                        let al = (rx[base + 2] as f32) * INV_BT_SCALE;
                        let ar = (rx[base + 5] as f32) * INV_BT_SCALE;
                        aux_blk_pk = aux_blk_pk.max(al.abs().max(ar.abs()));
                    }
                }
            }
            if bt_active {
                let (corr, corr_valid) = bt_aligner.process_block(bt_l, bt_r);
                BT_CORR_PACKED.store(
                    u32::from_le_bytes([
                        corr[0] as u8,
                        corr[1] as u8,
                        corr[2] as u8,
                        u8::from(corr_valid),
                    ]),
                    Ordering::Relaxed,
                );
            } else {
                bt_aligner.reset();
                BT_CORR_PACKED.store(0, Ordering::Relaxed);
            }
            let trrs_active = node.global.trrs_mic_enabled
                && node.global.hp_mode == 1
                && HP_PLUGGED_STATE.load(Ordering::Relaxed);
            if !trrs_active {
                mic_l.fill(0.0);
                mic_r.fill(0.0);
            }
            let mic_has_audio = TRRS_MIC.borrow_mut().process_block_sai6(
                &rx[rx_half..rx_half + AUDIO_BLOCK_SAMPLES * 6],
                mic_l,
                mic_r,
                trrs_active,
                node.global.trrs_mic_vol,
            );

            if usb_mode == 2 {
                // Re-Amp mode (`usb_mode == 2`): feed USB host playback into DSP chain.
                // When DAW playback is stopped, mute input unless dry monitoring is enabled.
                if usb_popped > 0 {
                    l_blk.copy_from_slice(usb_pb_l);
                    r_blk.copy_from_slice(usb_pb_r);
                } else if node.global.reamp_dry_monitor {
                    l_blk.copy_from_slice(dry_l);
                    r_blk.copy_from_slice(dry_l);
                } else {
                    l_blk.fill(0.0);
                    r_blk.fill(0.0);
                }
            } else {
                l_blk.copy_from_slice(dry_l);
                r_blk.copy_from_slice(dry_l);
            }

            let pend_sc = PENDING_SCENE_IDX.swap(0xFF, Ordering::AcqRel);
            if pend_sc < opengp150_core::SCENE_COUNT as u8 {
                let need_sync = node.select_scene_rt(pend_sc);
                if need_sync {
                    SCENE_NEED_ASSET_SYNC.store(true, Ordering::Release);
                }
                SCENE_UI_DIRTY.store(true, Ordering::Release);
            }
            let tuner_ext = node.tuner.enabled && node.tuner.input_src == 1;
            node.dsp.tuner_ext_input = tuner_ext;
            if tuner_ext {
                node.dsp.push_tuner_block(usb_pb_l);
            }
            if loop_mode {
                loop_send[0].fill(0.0);
                loop_send[1].fill(0.0);
                // Allow old PCM already queued on the host to drain while the new send starts.
                const SETTLING_BLOCKS: u8 = 8;
                let epoch = usb1::uac2_audio_epoch();
                let same_stream = loop_output.stream_epoch == epoch;
                if !same_stream {
                    loop_output.settled_blocks = 0;
                    loop_output.stream_epoch = epoch;
                }
                let return_ready = return_ready && same_stream;
                let ready = return_ready && loop_output.settled_blocks >= SETTLING_BLOCKS;
                let mut insert = opengp150_core::dsp::UsbFxLoopBlock::new(
                    loop_send,
                    ready.then_some(&*usb_playback),
                );
                node.service_stereo_audio_block_with_usb_loop(l_blk, r_blk, Some(&mut insert));
                let status = if !insert.visited() {
                    loop_output.settled_blocks = 0;
                    0
                } else if !usb1::uac2_loop_format_supported() && usb1::uac2_stream_open() {
                    loop_output.settled_blocks = 0;
                    4
                } else if ready {
                    2
                } else if matches!(loop_output.status, 2 | 3) {
                    3
                } else {
                    1
                };
                if !usb1::uac2_loop_format_supported() {
                    loop_send.fill([0.0; AUDIO_BLOCK_SAMPLES]);
                }
                if return_ready && matches!(status, 1 | 2 | 3) {
                    loop_output.settled_blocks = loop_output.settled_blocks.saturating_add(1);
                } else {
                    loop_output.settled_blocks = 0;
                }
                loop_output.render(status, l_blk, r_blk);
            } else {
                node.service_stereo_audio_block(l_blk, r_blk);
                if loop_output.status != 0 {
                    loop_output.render(0, l_blk, r_blk);
                }
            }
            node.dsp.raw_adc_peak = opengp150_core::dsp::sanitize_meter_peak(adc.raw_adc_peak);
            let adc_blk_pk = opengp150_core::dsp::sanitize_meter_peak(adc.raw_adc_block_peak);
            if adc_blk_pk > node.dsp.raw_adc_peak_hold_ui {
                node.dsp.raw_adc_peak_hold_ui = adc_blk_pk;
            }
            if adc_blk_pk > node.dsp.raw_adc_peak_hold_host {
                node.dsp.raw_adc_peak_hold_host = adc_blk_pk;
            }

            // Apply smooth 8 ms (384-sample) lock-free switch fade-out / fade-in right on the DSP wet bus.
            if sw_state == SW_FADING_OUT {
                let mut pos = SWITCH_FADE_POS.load(Ordering::Relaxed);
                const INV_FADE: f32 = 1.0 / (SW_FADE_SAMPLES as f32);
                for i in 0..AUDIO_BLOCK_SAMPLES {
                    let g = if pos < SW_FADE_SAMPLES {
                        let t = (pos as f32) * INV_FADE;
                        pos += 1;
                        1.0 - t
                    } else {
                        0.0
                    };
                    l_blk[i] *= g;
                    r_blk[i] *= g;
                }
                SWITCH_FADE_POS.store(pos, Ordering::Relaxed);
                if pos >= SW_FADE_SAMPLES {
                    MUTED_ZERO_BLOCKS.store(0, Ordering::Release);
                    SWITCH_STATE.store(SW_MUTED_LOADING, Ordering::Release);
                }
            } else if sw_state == SW_FADING_IN {
                let mut pos = SWITCH_FADE_POS.load(Ordering::Relaxed);
                const INV_FADE: f32 = 1.0 / (SW_FADE_SAMPLES as f32);
                for i in 0..AUDIO_BLOCK_SAMPLES {
                    let g = if pos < SW_FADE_SAMPLES {
                        let t = (pos as f32) * INV_FADE;
                        pos += 1;
                        t
                    } else {
                        1.0
                    };
                    l_blk[i] *= g;
                    r_blk[i] *= g;
                }
                SWITCH_FADE_POS.store(pos, Ordering::Relaxed);
                if pos >= SW_FADE_SAMPLES {
                    SWITCH_STATE.store(SW_RUNNING, Ordering::Release);
                }
            }

            let usb_pb_gain = if loop_mode || usb_mode == 2 || usb_popped == 0 {
                0.0
            } else {
                (node.global.usb_audio_vol.min(100) as f32) * 0.01
            };
            let bt_gain = if bt_active {
                (node.global.bt_vol.min(100) as f32) * 0.01
            } else {
                0.0
            };
            let out_trim = (node.global.output_vol.min(100) as f32) / 80.0;
            BT_GAIN_BITS.store(bt_gain.to_bits(), Ordering::Relaxed);
            USB_PB_GAIN_BITS.store(usb_pb_gain.to_bits(), Ordering::Relaxed);
            OUT_TRIM_BITS.store(out_trim.to_bits(), Ordering::Relaxed);

            let pre_clip = dma_isr_mix_and_output(
                node,
                drum_eng,
                &drum_cfg,
                tx,
                tx_half,
                dry_l,
                l_blk,
                r_blk,
                bt_l,
                bt_r,
                &usb_playback[0],
                &usb_playback[1],
                mic_has_audio,
                mic_l,
                mic_r,
                bt_gain,
                usb_pb_gain,
                out_trim,
                usb_mode,
                loop_mode.then_some(&*loop_send),
            );

            let blk_pk = opengp150_core::dsp::sanitize_meter_peak(node.dsp.output_peak);
            let prev_pk = opengp150_core::dsp::sanitize_meter_peak(f32::from_bits(
                ATOMIC_METER_PEAK_BITS.load(Ordering::Relaxed),
            ));
            if blk_pk > prev_pk {
                ATOMIC_METER_PEAK_BITS.store(blk_pk.to_bits(), Ordering::Relaxed);
            }
            let in_pk = opengp150_core::dsp::sanitize_meter_peak(node.dsp.input_block_peak);
            if adc_blk_pk >= 0.995 {
                ATOMIC_ADC_RAIL_CLIP.store(true, Ordering::Relaxed);
            }
            let prev_in_pk = opengp150_core::dsp::sanitize_meter_peak(f32::from_bits(
                ATOMIC_INPUT_PEAK_BITS.load(Ordering::Relaxed),
            ));
            if in_pk > prev_in_pk {
                ATOMIC_INPUT_PEAK_BITS.store(in_pk.to_bits(), Ordering::Relaxed);
            }
            let bt_blk_pk_clean = opengp150_core::dsp::sanitize_meter_peak(bt_blk_pk);
            let prev_bt_pk = opengp150_core::dsp::sanitize_meter_peak(f32::from_bits(
                ATOMIC_BT_I2S_PEAK_BITS.load(Ordering::Relaxed),
            ));
            if bt_blk_pk_clean > prev_bt_pk {
                ATOMIC_BT_I2S_PEAK_BITS.store(bt_blk_pk_clean.to_bits(), Ordering::Relaxed);
            }
            let aux_blk_pk_clean = opengp150_core::dsp::sanitize_meter_peak(aux_blk_pk);
            let prev_aux_pk = opengp150_core::dsp::sanitize_meter_peak(f32::from_bits(
                ATOMIC_AUX_I2S_PEAK_BITS.load(Ordering::Relaxed),
            ));
            if aux_blk_pk_clean > prev_aux_pk {
                ATOMIC_AUX_I2S_PEAK_BITS.store(aux_blk_pk_clean.to_bits(), Ordering::Relaxed);
            }
            if node.dsp.output_clip || pre_clip {
                ATOMIC_OUTPUT_CLIP.store(true, Ordering::Relaxed);
            }
            let cyc_used = hal::dwt_cyccnt().wrapping_sub(cyc_start);
            AUDIO_WINDOW_PEAK_CYC.fetch_max(cyc_used, Ordering::Relaxed);
            let budget_cyc = clocks::current_block_budget_cycles().max(1);
            node.dsp.update_dynamic_ir_budget_for(cyc_used, budget_cyc);
            let reseed = CPU_METER_RESEED.swap(false, Ordering::AcqRel);
            node.dsp.isr_cycles = if reseed || node.dsp.isr_cycles == 0 {
                cyc_used
            } else {
                (node.dsp.isr_cycles * 15 + cyc_used) >> 4
            };
            if cyc_used > node.dsp.isr_peak_cycles {
                node.dsp.isr_peak_cycles = cyc_used;
            }
            let disp_budget = clocks::current_display_budget_cycles().max(1);
            node.dsp.measured_cpu_pct =
                (((node.dsp.isr_cycles as f32) * 100.0) / (disp_budget as f32)).clamp(0.0, 99.9);
            if cyc_used > (budget_cyc * 97) / 100 {
                let streak = AUDIO_OVERRUN_STREAK.load(Ordering::Relaxed).saturating_add(1);
                if streak >= 2 {
                    AUDIO_OVERRUN_STREAK.store(0, Ordering::Relaxed);
                    AUDIO_OVERRUN_SKIP.store(1, Ordering::Relaxed);
                    AUDIO_LAST_OVERRUN_MS.store(TICK_MS.load(Ordering::Relaxed), Ordering::Relaxed);
                    AUDIO_HAD_OVERRUN.store(true, Ordering::Release);
                    let skips = AUDIO_OVERRUN_COUNT.fetch_add(1, Ordering::Relaxed).saturating_add(1);
                    node.dsp.overrun_skips = skips.min(u16::MAX as u32) as u16;
                } else {
                    AUDIO_OVERRUN_STREAK.store(streak, Ordering::Relaxed);
                }
            } else {
                AUDIO_OVERRUN_STREAK.store(0, Ordering::Relaxed);
            }
            hal::dsb();
        }
    }

    #[unsafe(no_mangle)]
    #[unsafe(link_section = ".text.itcm_irq")]
    pub unsafe extern "C" fn PIT_IRQHandler() {
        unsafe {
            clocks::pit_clear_flag(0);
            TICK_MS.fetch_add(1, Ordering::Relaxed);
            hal::dsb();
        }
    }

    unsafe fn force_resync_sai1_edma() {
        unsafe {
            with_irq_off(|| {
                let dma_tx = DMA_TX_BUF.borrow_mut();
                let dma_rx = DMA_RX_BUF.borrow_mut();
                dma_tx.fill(0);
                dma_rx.fill(0);
                AUDIO_OVERRUN_SKIP.store(0, Ordering::Relaxed);
                AUDIO_OVERRUN_STREAK.store(0, Ordering::Relaxed);
                sai_codec::start_sai1_edma(
                    dma_tx.as_ptr(),
                    dma_rx.as_mut_ptr(),
                    DMA_TX_WORDS as u16,
                    DMA_RX_WORDS as u16,
                );
            });
        }
    }

    unsafe fn resync_sai1_after_flash() {
        unsafe {
            if sai_codec::sai1_has_fifo_error() {
                force_resync_sai1_edma();
            } else {
                sai_codec::clear_sai1_errors();
            }
        }
    }

    unsafe fn begin_preset_switch(_node: &mut FwNode) {
        if SWITCH_STATE.load(Ordering::Acquire) != SW_MUTED_LOADING {
            SWITCH_FADE_POS.store(0, Ordering::Release);
            MUTED_ZERO_BLOCKS.store(0, Ordering::Release);
            SWITCH_STATE.store(SW_FADING_OUT, Ordering::Release);
        }
        // Wait non-blockingly for 8 ms fade-out (6 blocks) + >= 2 clean zeroed DMA blocks.
        let deadline = TICK_MS.load(Ordering::Relaxed).wrapping_add(24);
        loop {
            usb1::flush_midi_tx(16);
            if SWITCH_STATE.load(Ordering::Acquire) == SW_MUTED_LOADING
                && MUTED_ZERO_BLOCKS.load(Ordering::Acquire) >= 2
            {
                break;
            }
            if TICK_MS.load(Ordering::Relaxed).wrapping_sub(deadline) < 0x8000_0000 {
                SWITCH_STATE.store(SW_MUTED_LOADING, Ordering::Release);
                break;
            }
            core::hint::spin_loop();
        }
    }

    unsafe fn finish_switch_fade_in(node: &mut FwNode) {
        unsafe {
            // 1) Pre-bump DVFS clock while MUTED (before chunked NAM prewarm) so NAM prewarms fast
            //    and heavy AUTO/TURBO presets start with full cycle headroom.
            if node.dsp.preset_uses_nam()
                && (node.global.cpu_mode == 0 || node.global.cpu_mode == 4)
            {
                let die_c = clocks::tempmon_read_celsius();
                let pre_mhz = if die_c <= 70 {
                    792
                } else if die_c < 75 {
                    720
                } else {
                    600
                };
                if clocks::current_cpu_mhz() < pre_mhz {
                    clocks::ramp_dcdc_for_mhz(pre_mhz, true);
                    with_irq_off(|| {
                        clocks::set_arm_clock_fast(pre_mhz);
                    });
                    clocks::ramp_dcdc_for_mhz(pre_mhz, false);
                    node.dsp.cpu_mhz = clocks::current_cpu_mhz();
                }
            }

            // 2) Instant O(1) prewarm for A2-Lite (`prewarm_constant`), or chunked prewarm for legacy models.
            if node.dsp.preset_uses_nam() && node.dsp.nam.loaded && !node.dsp.nam.prewarmed {
                if node.dsp.nam.is_a2_lite {
                    node.dsp.nam.prewarm_a2_lite_instant();
                } else {
                    let (drive, level) = node.active_nam_knobs();
                    node.dsp.nam.begin_async_prewarm(drive, level);
                    while !node.dsp.nam.step_async_prewarm(256) {
                        usb1::flush_midi_tx(16);
                        let _ = controls_uart::pmu_service_10ms(TICK_MS.load(Ordering::Relaxed));
                    }
                }
            }
            {
                let nb = node.dsp.nam_b_mut();
                if nb.loaded && !nb.prewarmed {
                    if nb.is_a2_lite {
                        nb.prewarm_a2_lite_instant();
                    } else {
                        nb.begin_async_prewarm(50.0, 50.0);
                        while !nb.step_async_prewarm(256) {}
                    }
                }
            }
            node.dsp.cab_nam_prewarm_if_needed();
            // Reset post-NAM EQ & Cab IR overlap buffers cleanly before unmuting so first block has zero transient.
            node.dsp.ensure_ir_partitions_ready();
            node.dsp.reset_nam_post_eq();

            if sai_codec::sai1_has_fifo_error() {
                force_resync_sai1_edma();
            } else {
                sai_codec::clear_sai1_errors();
            }
            AUDIO_RESYNC_REQ.store(false, Ordering::Release);
            AUDIO_HAD_OVERRUN.store(false, Ordering::Release);
            AUDIO_OVERRUN_STREAK.store(0, Ordering::Relaxed);
            AUDIO_OVERRUN_SKIP.store(0, Ordering::Relaxed);
            node.dsp.overrun_skips = 0;
            node.dsp.isr_peak_cycles = 0;
            CPU_METER_RESEED.store(true, Ordering::Release);
            SWITCH_FADE_POS.store(0, Ordering::Release);
            // 3) Publish `FadingIn` (`Release`) so ISR starts new preset cleanly on the next block boundary.
            SWITCH_STATE.store(SW_FADING_IN, Ordering::Release);
        }
    }

    #[allow(dead_code)]
    unsafe fn switch_preset_glitch_free(node: &mut FwNode, slot: u16) {
        unsafe {
            begin_preset_switch(node);
            node.switch_preset(slot);
            finish_switch_fade_in(node);
        }
    }

    unsafe fn step_preset_glitch_free(node: &mut FwNode, delta: i8) {
        unsafe {
            begin_preset_switch(node);
            node.step_preset(delta);
            finish_switch_fade_in(node);
        }
    }

    #[inline(never)]
    unsafe fn persist_globals(node: &FwNode) {
        let mut g_bytes = [0u8; GlobalSettings::WIRE_LEN];
        let mut g_flash = node.global;
        // EXTREME (864 MHz) stays an opt-in runtime mode so an unstable clock never bootloops on cold power-up.
        if g_flash.cpu_mode >= 5 {
            g_flash.cpu_mode = 4;
        }
        g_flash.encode(&mut g_bytes);
        let mut wb_bytes = [0u8; opengp150_core::whitebox::OWBX_WIRE_LEN];
        node.dsp.whitebox.spec.encode(&mut wb_bytes);
        let mut lcd_screens = [[0u8; opengp150_core::CUSTOM_LCD_WIRE_LEN]; opengp150_core::CUSTOM_LCD_SCREEN_COUNT];
        for sid in 0..opengp150_core::CUSTOM_LCD_SCREEN_COUNT {
            node.custom_lcd_screen(sid as u8).encode(&mut lcd_screens[sid]);
        }
        let _ = unsafe {
            flexspi::save_globals_with_lcd_screens_to_flash(
                node.active_slot,
                &g_bytes,
                Some(&wb_bytes),
                Some(&lcd_screens),
            )
        };
        unsafe { resync_sai1_after_flash() };
    }

    unsafe fn persist_bank_slot(node: &mut FwNode, slot: u16) -> bool {
        let bank_idx = opengp150_core::normalize_preset_slot(slot) as usize;
        let mut midi_bytes = [0u8; PresetMidiConfig::WIRE_LEN];
        if let Some(mc) = node.bank_midi_cfgs_mut().get(bank_idx) {
            mc.encode(&mut midi_bytes);
        }
        let mut scenes_bytes = [0u8; opengp150_core::PRESET_SCENES_WIRE_LEN];
        if let Some(sc) = node.bank_scenes_ref().get(bank_idx) {
            sc.encode(&mut scenes_bytes);
        }
        let Some((preset, ctrl)) = node.bank_slot_mut(bank_idx) else {
            return false;
        };
        let mut ctrl_bytes = [0u8; PresetControlMap::WIRE_LEN];
        ctrl.encode(&mut ctrl_bytes);
        let ok = unsafe {
            flexspi::save_preset_with_midi_and_scenes_to_flash(
                bank_idx,
                preset,
                &ctrl_bytes,
                Some(&midi_bytes),
                Some(&scenes_bytes),
            )
        };
        unsafe { resync_sai1_after_flash() };
        ok
    }

    unsafe fn persist_active_bank(node: &FwNode) -> bool {
        let bank_idx = opengp150_core::normalize_preset_slot(node.active_slot) as usize;
        let mut ctrl_bytes = [0u8; PresetControlMap::WIRE_LEN];
        node.ctrl_map.encode(&mut ctrl_bytes);
        let mut midi_bytes = [0u8; PresetMidiConfig::WIRE_LEN];
        node.midi_cfg.encode(&mut midi_bytes);
        let mut scenes_bytes = [0u8; opengp150_core::PRESET_SCENES_WIRE_LEN];
        node.active_scenes.encode(&mut scenes_bytes);
        let ok = unsafe {
            flexspi::save_preset_with_midi_and_scenes_to_flash(
                bank_idx,
                &node.active_preset,
                &ctrl_bytes,
                Some(&midi_bytes),
                Some(&scenes_bytes),
            )
        };
        unsafe { resync_sai1_after_flash() };
        ok
    }

    /// Flushes any debounced edit on its original dirty slot *before* switching to a different slot.
    unsafe fn flush_pending_bank_save(node: &mut FwNode, pending: &mut Option<(u16, u32)>) {
        if let Some((dirty_slot, _)) = pending.take()
            && node.global.auto_save_preset
        {
            let _ = unsafe { persist_bank_slot(node, dirty_slot) };
        }
    }

    unsafe fn flush_tx_links(bt: &mut BtLinkState) {
        let mut rx_dma = [0u8; opengp150_core::bt_proto::LPSPI1_DMA_FRAME_LEN];
        let now_ms = TICK_MS.load(Ordering::Relaxed);
        for _ in 0..8 {
            if !bt.has_pending_tx() {
                break;
            }
            if !unsafe { lpspi::lpspi1_service(now_ms, bt, &mut rx_dma) } {
                break;
            }
        }
        usb1::flush_midi_tx(8192);
    }

    unsafe fn emit_bulk_status_both(node: &mut FwNode, bt: &mut BtLinkState) {
        node.emit_bulk_status(|reply| {
            let _ = unsafe { usb1::send_midi_sysex(reply) };
            let _ = bt.queue_ble_midi_tx(reply);
        });
    }

    unsafe fn step_yielded_bulk_flash(
        node: &mut FwNode,
        bt: &mut BtLinkState,
        now_ms: u32,
        ota_reboot_due_ms: &mut Option<u32>,
    ) -> bool {
        use opengp150_core::{BulkError, BulkTarget};

        if !node.bulk_commit_pending {
            return false;
        }
        let target = node.bulk.target;
        let slot = node.bulk.slot as usize;
        match target {
            BulkTarget::CabIr => {
                node.dirty_cab_mask &= !(1u16 << slot.min(15));
                if let Some((meta, taps_l, taps_r)) = node.cab_bank_slot_data_stereo(slot) {
                    let long_nm = node.cab_long_names_ref()[slot];
                    if !unsafe {
                        flexspi::save_cab_slot_to_flash(slot, &meta.name, &long_nm, taps_l, taps_r)
                    } {
                        node.bulk.fail_flash(BulkError::FlashWriteFailed);
                        node.bulk_commit_pending = false;
                        unsafe { emit_bulk_status_both(node, bt) };
                        return true;
                    }
                }
                let _ = unsafe { persist_active_bank(node) };
                unsafe { resync_sai1_after_flash() };
                node.flash_diag = unsafe { flexspi::flash_diag_bytes() };
                node.bulk.finish_flash();
                node.bulk_commit_pending = false;
                unsafe { emit_bulk_status_both(node, bt) };
            }
            BulkTarget::Nam => {
                let step = node.bulk.flash_sector_cursor as usize;
                let ok = if step < 3 {
                    if let Some((meta, true, opnm)) = node.nam_bank_slot_data(slot) {
                        let long_nm = node.nam_long_names_ref()[slot];
                        unsafe {
                            flexspi::save_nam_slot_sector_step(
                                slot,
                                step,
                                &meta.name,
                                &long_nm,
                                opnm,
                            )
                        }
                    } else {
                        false
                    }
                } else {
                    node.dirty_nam_mask &= !(1u16 << slot.min(15));
                    let bank_ok = unsafe { persist_active_bank(node) };
                    unsafe { resync_sai1_after_flash() };
                    node.flash_diag = unsafe { flexspi::flash_diag_bytes() };
                    bank_ok
                };
                if !ok {
                    node.bulk.fail_flash(BulkError::FlashWriteFailed);
                    node.bulk_commit_pending = false;
                    unsafe { emit_bulk_status_both(node, bt) };
                    return true;
                }
                let next_step = step + 1;
                node.bulk.flash_sector_cursor = next_step as u32;
                if next_step < 4 {
                    node.bulk.advance_flash_progress(next_step as u32, 4);
                } else {
                    node.bulk.finish_flash();
                    node.bulk_commit_pending = false;
                }
                unsafe { emit_bulk_status_both(node, bt) };
            }
            BulkTarget::UserFx => {
                let step = node.bulk.flash_sector_cursor as usize;
                let ok = if slot < opengp150_core::USER_FX_SLOTS && step < 8 {
                    if let Some(bank) = node.dsp.user_fx_bank_ref() {
                        let rt = &bank.slots[slot];
                        let total = (rt.pkg_len as usize).min(opengp150_core::USER_FX_MAX_BYTES);
                        if rt.occupied {
                            unsafe { flexspi::save_user_fx_sector_step(slot, step, &rt.code[..total]) }
                        } else {
                            false
                        }
                    } else {
                        false
                    }
                } else {
                    false
                };
                if !ok {
                    node.bulk.fail_flash(BulkError::FlashWriteFailed);
                    node.bulk_commit_pending = false;
                    unsafe { emit_bulk_status_both(node, bt) };
                    return true;
                }
                let next_step = step + 1;
                node.bulk.flash_sector_cursor = next_step as u32;
                if next_step < 8 {
                    node.bulk.advance_flash_progress(next_step as u32, 8);
                } else {
                    unsafe { resync_sai1_after_flash() };
                    node.flash_diag = unsafe { flexspi::flash_diag_bytes() };
                    node.bulk.finish_flash();
                    node.bulk_commit_pending = false;
                }
                unsafe { emit_bulk_status_both(node, bt) };
            }
            BulkTarget::OtaApp => {
                let total_len = node.bulk.total_len as usize;
                let total_sectors = total_len.div_ceil(flexspi::FLASH_SECTOR_SIZE as usize) as u32;
                let sec_idx = node.bulk.flash_sector_cursor;
                let byte_off = (sec_idx as usize) * (flexspi::FLASH_SECTOR_SIZE as usize);
                let end = (byte_off + flexspi::FLASH_SECTOR_SIZE as usize).min(total_len);
                let ok = {
                    let stage = node.ota_stage_slice();
                    if byte_off >= end || end > stage.len() {
                        false
                    } else {
                        unsafe {
                            flexspi::ota_program_sector_4k_verified(
                                flexspi::FLASH_OTA_APP_BASE + byte_off as u32,
                                &stage[byte_off..end],
                            )
                        }
                    }
                };
                if !ok {
                    node.bulk.fail_flash(BulkError::FlashVerifyFailed);
                    node.bulk_commit_pending = false;
                    unsafe { emit_bulk_status_both(node, bt) };
                    return true;
                }
                let next_sec = sec_idx + 1;
                node.bulk.flash_sector_cursor = next_sec;
                if next_sec < total_sectors {
                    node.bulk.advance_flash_progress(next_sec, total_sectors);
                } else {
                    let hdr_ok = {
                        let stage = node.ota_stage_slice();
                        let hdr_len = stage.len().min(40);
                        hdr_len >= 40
                            && unsafe {
                                flexspi::verify_span_ip(
                                    flexspi::FLASH_OTA_APP_BASE,
                                    &stage[..hdr_len],
                                )
                            }
                    };
                    if !hdr_ok {
                        node.bulk.fail_flash(BulkError::FlashVerifyFailed);
                        node.bulk_commit_pending = false;
                        unsafe { emit_bulk_status_both(node, bt) };
                        return true;
                    }
                    node.bulk.finish_flash();
                    node.bulk_commit_pending = false;
                    *ota_reboot_due_ms = Some(now_ms.wrapping_add(450));
                }
                unsafe { emit_bulk_status_both(node, bt) };
            }
        }
        true
    }

    #[inline(never)]
    unsafe fn persist_dirty_banks(node: &mut FwNode) {
        let mut wrote = false;
        let cab_mask = node.dirty_cab_mask;
        if cab_mask != 0 {
            node.dirty_cab_mask = 0;
            wrote = true;
            for idx in 0..opengp150_core::CAB_IR_BANK {
                if (cab_mask & (1u16 << idx)) != 0
                    && let Some((meta, taps_l, taps_r)) = node.cab_bank_slot_data_stereo(idx)
                {
                    let long_nm = node.cab_long_names_ref()[idx];
                    let _ = unsafe {
                        flexspi::save_cab_slot_to_flash(idx, &meta.name, &long_nm, taps_l, taps_r)
                    };
                }
            }
        }
        let nam_mask = node.dirty_nam_mask;
        if nam_mask != 0 {
            node.dirty_nam_mask = 0;
            wrote = true;
            for idx in 0..opengp150_core::NAM_BANK {
                if (nam_mask & (1u16 << idx)) != 0
                    && let Some((meta, true, opnm)) = node.nam_bank_slot_data(idx)
                {
                    let long_nm = node.nam_long_names_ref()[idx];
                    let _ = unsafe { flexspi::save_nam_slot_to_flash(idx, &meta.name, &long_nm, opnm) };
                }
            }
        }
        let ufx_dirty = node.dirty_user_fx_mask;
        if ufx_dirty != 0 {
            node.dirty_user_fx_mask = 0;
            wrote = true;
            if let Some(bank) = node.dsp.user_fx_bank_ref() {
                for idx in 0..opengp150_core::USER_FX_SLOTS {
                    if (ufx_dirty & (1u8 << idx)) != 0 && bank.slots[idx].occupied {
                        let total = (bank.slots[idx].pkg_len as usize)
                            .min(opengp150_core::USER_FX_MAX_BYTES);
                        let _ = unsafe {
                            flexspi::save_user_fx_header_sector(idx, &bank.slots[idx].code[..total])
                        };
                    }
                }
            }
        }
        let ufx_erase = node.erase_user_fx_mask;
        if ufx_erase != 0 {
            node.erase_user_fx_mask = 0;
            wrote = true;
            for idx in 0..opengp150_core::USER_FX_SLOTS {
                if (ufx_erase & (1u8 << idx)) != 0 {
                    let _ = unsafe { flexspi::erase_user_fx_slot_if_present(idx) };
                }
            }
        }
        if wrote {
            unsafe { resync_sai1_after_flash() };
        }
    }

    #[inline]
    fn slot_is_heavy_asset_cat(eid: u32, slot: usize) -> bool {
        if opengp150_core::is_effect_empty(eid) {
            return false;
        }
        let cat = effect_category_from_id(eid, slot);
        cat == 3 || cat == 6 || opengp150_core::is_amp_mix_effect(eid, slot)
    }

    #[inline]
    fn param_needs_muted_switch(eid: u32, slot: usize, p_idx: usize) -> bool {
        if opengp150_core::is_effect_empty(eid) {
            return false;
        }
        let cat = effect_category_from_id(eid, slot);
        match cat {
            3 => p_idx == opengp150_core::NAM_SLOT_PARAM_IDX || p_idx == opengp150_core::MODEL_PARAM_IDX,
            6 => p_idx == opengp150_core::CAB_IR_SLOT_PARAM_IDX,
            12 => p_idx == 0 || p_idx == 6,
            _ => false,
        }
    }

    #[inline(never)]
    unsafe fn handle_dirty_factory_reset(
        node: &mut FwNode,
        pending_bank_save: &mut Option<(u16, u32)>,
        global_save_due_ms: &mut Option<u32>,
    ) {
        let Some(scope) = node.dirty_factory_reset.take() else {
            return;
        };
        unsafe { begin_preset_switch(node) };
        unsafe { persist_globals(node) };
        *pending_bank_save = None;
        *global_save_due_ms = None;
        if scope >= 1 {
            for slot in (opengp150_core::PRESET_SLOT_MIN as usize)..=(opengp150_core::PRESET_SLOT_MAX as usize) {
                let _ = unsafe { flexspi::erase_preset_sector_if_present(slot) };
            }
            for idx in 0..opengp150_core::SETLIST_COUNT {
                let _ = unsafe { flexspi::erase_setlist_sector_if_present(idx) };
            }
            let _ = unsafe { persist_active_bank(node) };
        }
        if scope >= 2 {
            for idx in 0..opengp150_core::CAB_IR_BANK {
                let _ = unsafe { flexspi::erase_cab_slot_if_present(idx) };
            }
            for idx in 0..opengp150_core::NAM_BANK {
                let _ = unsafe { flexspi::erase_nam_slot_if_present(idx) };
            }
            for idx in 0..opengp150_core::USER_FX_SLOTS {
                let _ = unsafe { flexspi::erase_user_fx_slot_if_present(idx) };
            }
            node.erase_user_fx_mask = 0;
            node.dirty_user_fx_mask = 0;
            unsafe {
                SDRAM_LOOPER_BUF_L.borrow_mut().fill(0);
                SDRAM_LOOPER_UNDO_L.borrow_mut().fill(0);
            }
        }
        DRUM_TONE_ATOM.store(node.global.drum_tone, Ordering::Relaxed);
        DRUM_PHONES_ONLY_ATOM.store(node.global.drum_phones_only, Ordering::Relaxed);
        unsafe { lpspi::set_backlight_brightness(node.global.lcd_brightness) };
        node.flash_diag = unsafe { flexspi::flash_diag_bytes() };
        unsafe {
            resync_sai1_after_flash();
            finish_switch_fade_in(node);
        }
    }

    #[inline(never)]
    fn whitebox_spec_crc(spec: &opengp150_core::whitebox::WhiteboxSpec) -> u32 {
        let mut buf = [0u8; opengp150_core::whitebox::OWBX_WIRE_LEN];
        spec.encode(&mut buf);
        opengp150_core::crc32_ieee(&buf)
    }

    #[inline(never)]
    fn ctrl_map_crc(c: &PresetControlMap) -> u32 {
        let mut buf = [0u8; PresetControlMap::WIRE_LEN];
        c.encode(&mut buf);
        opengp150_core::crc32_ieee(&buf)
    }

    #[inline(never)]
    fn midi_cfg_crc(m: &PresetMidiConfig) -> u32 {
        let mut buf = [0u8; PresetMidiConfig::WIRE_LEN];
        m.encode(&mut buf);
        opengp150_core::crc32_ieee(&buf)
    }

    #[inline(never)]
    fn global_settings_crc(g: &GlobalSettings) -> u32 {
        let mut buf = [0u8; GlobalSettings::WIRE_LEN];
        g.encode(&mut buf);
        opengp150_core::crc32_ieee(&buf)
    }

    #[inline(never)]
    unsafe fn init_user_fx_bank_from_flash(node: &mut FwNode) {
        unsafe {
            let bank = SDRAM_USER_FX_BANK.borrow_mut();
            bank.clear_all();
            node.dsp.attach_user_fx_bank(bank);
            node.user_fx_cache_flush = Some(hal::flush_code_region);
            let sr = node.dsp.sample_rate.max(44_100) as f32;
            let staging = node.user_fx_bulk_staging_mut();
            for slot in 0..opengp150_core::USER_FX_SLOTS {
                if let Some(len) = flexspi::load_user_fx_from_flash(slot, staging) {
                    let _ = node.dsp.user_fx_bank_mut().map(|b| {
                        b.load_package(slot, &staging[..len], Some(hal::flush_code_region), sr)
                    });
                }
            }
        }
    }

    #[inline(never)]
    unsafe fn init_setlist_bank_from_flash(node: &mut FwNode) {
        unsafe {
            let sl_bank = SETLIST_BANK.borrow_mut();
            sl_bank.reset_defaults();
            for i in 0..opengp150_core::SETLIST_COUNT {
                if let Some(loaded) = flexspi::load_setlist_from_flash(i) {
                    sl_bank.lists[i] = loaded;
                }
            }
            node.attach_setlist_bank(sl_bank);
        }
        unsafe { init_user_fx_bank_from_flash(node) };
    }

    #[inline(never)]
    #[allow(clippy::too_many_arguments)]
    unsafe fn process_sysex_frame_on_link(
        node: &mut FwNode,
        rx: &mut FwSysExReceiver,
        bt: &mut opengp150_core::bt_proto::BtLinkState,
        panel: &mut PanelUiState,
        syx_slice: &[u8],
        is_ble: bool,
        pending_bank_save: &mut Option<(u16, u32)>,
        global_save_due_ms: &mut Option<u32>,
        ui_dirty: &mut bool,
        full_clear_next: &mut bool,
        now_tick: u32,
    ) {
        unsafe {
            let is_preset_sw = with_irq_off(|| {
                FwSysExReceiver::sysex_needs_muted_switch_for_node(node, syx_slice)
            });
            if is_preset_sw {
                flush_pending_bank_save(node, pending_bank_save);
                begin_preset_switch(node);
            }
            let mut run_sysex = || {
                let ps = node.active_slot;
                let pg_crc = global_settings_crc(&node.global);
                let pg_fs_mode = node.global.footswitch_mode;
                let pg_startup_view = node.global.startup_view;
                let pc_crc = ctrl_map_crc(&node.ctrl_map);
                let pm_crc = midi_cfg_crc(&node.midi_cfg);
                let pp_crc = opengp150_core::crc32_ieee(&node.active_preset);
                let pfw = node.fw_status.state;
                let pwb_crc = whitebox_spec_crc(&node.dsp.whitebox.spec);
                if is_ble {
                    let _ = rx.process_sysex(node, syx_slice, |reply| {
                        let _ = bt.queue_ble_midi_tx(reply);
                    });
                } else {
                    let _ = rx.process_sysex(node, syx_slice, |reply| {
                        let _ = usb1::send_midi_sysex(reply);
                    });
                }
                (ps, pg_crc, pg_fs_mode, pg_startup_view, pc_crc, pm_crc, pp_crc, pfw, pwb_crc)
            };
            let (prev_s, prev_g_crc, prev_fs_mode, prev_startup_view, prev_c_crc, prev_m_crc, prev_p_crc, prev_fw, prev_wb_crc) =
                if is_preset_sw {
                    run_sysex()
                } else {
                    with_irq_off(run_sysex)
                };
            let need_post_prewarm = !is_preset_sw
                && with_irq_off(|| node.dsp.preset_uses_nam() && !node.dsp.nam.prewarmed);
            if need_post_prewarm {
                begin_preset_switch(node);
            }
            if node.active_slot != prev_s || is_preset_sw || need_post_prewarm {
                finish_switch_fade_in(node);
            }
            let cur_p_crc = opengp150_core::crc32_ieee(&node.active_preset);
            if node.active_slot != prev_s || cur_p_crc != prev_p_crc {
                let sel = (panel.selected_block as usize).min(BLOCK_COUNT - 1);
                let eid = with_irq_off(|| node.dsp.slots[sel].effect_id);
                sync_panel_param_menu_eid(panel, eid, false);
            }
            let wb_changed = whitebox_spec_crc(&node.dsp.whitebox.spec) != prev_wb_crc;
            let global_changed = global_settings_crc(&node.global) != prev_g_crc;
            let activate_custom = with_irq_off(|| {
                let a = node.pending_lcd_view_activate;
                node.pending_lcd_view_activate = false;
                a
            });
            if let Some(en) = with_irq_off(|| node.bt_enabled_req.take()) {
                panel.bt_active = en;
                BT_AUDIO_ACTIVE.store(en, Ordering::Release);
                bt.set_bt_enabled(en);
            }
            if activate_custom || (global_changed && node.global.startup_view != prev_startup_view) {
                let target_main = lpspi::LcdNavState::new_for_boot(
                    node.global.startup_view,
                    node.global.footswitch_mode,
                )
                .main_view;
                panel.nav.set_main_view(target_main);
                panel.page = target_main;
                panel.stomp_help_open = false;
                panel.param_editing = false;
                *full_clear_next = true;
            }
            if global_changed {
                if node.global.footswitch_mode != prev_fs_mode {
                    panel.page = match node.global.footswitch_mode {
                        1 => lpspi::UiPage::StompGig,
                        4 => lpspi::UiPage::SetlistDeck,
                        _ if node.global.startup_view == opengp150_core::STARTUP_VIEW_CUSTOM => {
                            lpspi::UiPage::CustomMain
                        }
                        _ => lpspi::UiPage::Home,
                    };
                    panel.nav.sync_main_page(panel.page);
                    panel.param_editing = false;
                    *full_clear_next = true;
                }
                apply_global_hw_pins(&node.global);
                if !(panel.page == lpspi::UiPage::ExpMenu
                    && (panel.param_editing || panel.exp_draft.dirty))
                {
                    panel.exp_draft.begin(&node.global);
                }
                bt.set_trrs_mic_active(
                    iomuxc::gpio_read_pin(iomuxc::GPIO1_BASE, 22)
                        && node.global.hp_mode == 1,
                );
            }
            if node.fw_status.state == 1 && prev_fw != 1 {
                usb1::request_bootloader_reboot();
            }
            if !node.bulk_commit_pending {
                if node.dirty_factory_reset.is_some() {
                    handle_dirty_factory_reset(node, pending_bank_save, global_save_due_ms);
                } else if let Some(save_slot) = node.dirty_save_slot.take() {
                    flush_tx_links(bt);
                    let _ = persist_bank_slot(node, save_slot);
                    persist_globals(node);
                    *pending_bank_save = None;
                    node.flash_diag = flexspi::flash_diag_bytes();
                } else if let Some(sl_idx) = node.dirty_setlist_save.take() {
                    flush_tx_links(bt);
                    if let Some(bank) = node.setlist_bank_ref() {
                        let _ = flexspi::save_setlist_to_flash(
                            sl_idx as usize,
                            &bank.lists[(sl_idx as usize).min(opengp150_core::SETLIST_COUNT - 1)],
                        );
                        resync_sai1_after_flash();
                    }
                } else if !node.bulk.is_active()
                    && (global_changed || node.active_slot != prev_s || wb_changed)
                {
                    persist_globals(node);
                }
                if node.dirty_cab_mask != 0
                    || node.dirty_nam_mask != 0
                    || node.dirty_user_fx_mask != 0
                    || node.erase_user_fx_mask != 0
                {
                    flush_tx_links(bt);
                    persist_dirty_banks(node);
                    let _ = persist_active_bank(node);
                    *pending_bank_save = None;
                    node.flash_diag = flexspi::flash_diag_bytes();
                } else if node.active_slot != prev_s {
                    flush_pending_bank_save(node, pending_bank_save);
                } else if !node.bulk.is_active()
                    && (ctrl_map_crc(&node.ctrl_map) != prev_c_crc
                        || midi_cfg_crc(&node.midi_cfg) != prev_m_crc
                        || cur_p_crc != prev_p_crc)
                {
                    *pending_bank_save = Some((node.active_slot, now_tick.wrapping_add(600)));
                }
            }
            *ui_dirty = true;
        }
    }

    #[inline(never)]
    unsafe fn restore_globals_and_lcd_from_flash(node: &mut FwNode) -> u16 {
        let mut g_bytes = [0u8; GlobalSettings::WIRE_LEN];
        let mut wb_bytes = [0u8; opengp150_core::whitebox::OWBX_WIRE_LEN];
        let mut lcd_screens = [[0u8; opengp150_core::CUSTOM_LCD_WIRE_LEN]; opengp150_core::CUSTOM_LCD_SCREEN_COUNT];
        let restored_slot = unsafe {
            flexspi::load_globals_with_lcd_screens_from_flash(
                &mut g_bytes,
                Some(&mut wb_bytes),
                Some(&mut lcd_screens),
            )
        };
        for sid in 0..opengp150_core::CUSTOM_LCD_SCREEN_COUNT {
            if let Some(layout) = opengp150_core::CustomLcdLayout::decode(&lcd_screens[sid]) {
                node.set_custom_lcd_screen(sid as u8, layout);
            }
        }
        let mut target_slot = opengp150_core::PRESET_SLOT_MIN;
        if let Some((slot, glen)) = restored_slot {
            if let Some(mut g) = GlobalSettings::decode(&g_bytes[..glen]) {
                if g.cpu_mode >= 5 {
                    g.cpu_mode = 4;
                }
                if g.bt_vol == 0 && g.usb_audio_vol == 0 && g.usb_rec_vol == 0 {
                    g.bt_vol = 80;
                    g.usb_audio_vol = 80;
                    g.usb_rec_vol = 80;
                }
                node.global = g;
                node.dsp.no_cab_left = g.no_cab_left;
                node.dsp.no_cab_right = g.no_cab_right;
            }
            target_slot = opengp150_core::normalize_preset_slot(slot);
        }
        if let Some(wb) = opengp150_core::whitebox::WhiteboxSpec::decode(&wb_bytes) {
            node.dsp.whitebox.load_spec(wb);
        }
        target_slot
    }

    #[inline(never)]
    unsafe fn restore_from_nor_flash(node: &mut FwNode) -> u16 {
        let target_slot = unsafe { restore_globals_and_lcd_from_flash(node) };
        for idx in 0..opengp150_core::CAB_IR_BANK {
            let mut name = [0u8; 16];
            let mut long_name = [0u8; opengp150_core::SLOT_LONG_NAME_LEN];
            let (n, is_stereo) = {
                let mut taps_l = [0i16; opengp150_core::CAB_IR_BANK_TAPS];
                let mut taps_r = [0i16; opengp150_core::CAB_STEREO_IR_TAPS];
                let (cnt, st) = unsafe {
                    flexspi::load_cab_slot_from_flash(
                        idx,
                        &mut name,
                        &mut long_name,
                        &mut taps_l,
                        Some(&mut taps_r),
                    )
                };
                if cnt > 0 {
                    node.cab_ir_bank_mut()[idx][..cnt].copy_from_slice(&taps_l[..cnt]);
                    if st {
                        node.cab_ir_bank_r_mut()[idx][..cnt].copy_from_slice(&taps_r[..cnt]);
                    }
                }
                (cnt, st)
            };
            if n > 0 {
                node.commit_restored_cab_slot_in_place_stereo(idx, &name, &long_name, n, is_stereo);
            }
        }
        for idx in 0..opengp150_core::NAM_BANK {
            let mut name = [0u8; 16];
            let mut long_name = [0u8; opengp150_core::SLOT_LONG_NAME_LEN];
            let ok = {
                let opnm = &mut node.nam_bank_mut()[idx];
                unsafe { flexspi::load_nam_slot_from_flash(idx, &mut name, &mut long_name, opnm) }
            };
            if ok {
                node.commit_restored_nam_slot_in_place(idx, &name, &long_name);
            }
        }
        for bank_idx in (opengp150_core::PRESET_SLOT_MIN as usize)..=(opengp150_core::PRESET_SLOT_MAX as usize) {
            let mut preset = [0u8; PRESET_LEN];
            let mut ctrl_bytes = [0u8; PresetControlMap::WIRE_LEN];
            let mut ctrl_len: usize = 0;
            let mut midi_bytes = [0u8; PresetMidiConfig::WIRE_LEN];
            let mut scenes_bytes = [0u8; opengp150_core::PRESET_SCENES_WIRE_LEN];
            if unsafe {
                flexspi::load_preset_with_midi_and_scenes_from_flash(
                    bank_idx,
                    &mut preset,
                    &mut ctrl_bytes,
                    &mut ctrl_len,
                    Some(&mut midi_bytes),
                    Some(&mut scenes_bytes),
                )
            } {
                let base3 = 0x84 + 3 * 0x44;
                let base4 = 0x84 + 4 * 0x44;
                let id3 = u32::from_le_bytes([
                    preset[base3 + 4],
                    preset[base3 + 5],
                    preset[base3 + 6],
                    preset[base3 + 7],
                ]);
                let id4 = u32::from_le_bytes([
                    preset[base4 + 4],
                    preset[base4 + 5],
                    preset[base4 + 6],
                    preset[base4 + 7],
                ]);
                let schema = u16::from_le_bytes([
                    preset[opengp150_core::PRESET_SCHEMA_OFFSET],
                    preset[opengp150_core::PRESET_SCHEMA_OFFSET + 1],
                ]);
                if schema < opengp150_core::PRESET_SCHEMA_V3
                    && (id3 >> 16) == 0xE404
                    && (id4 >> 16) == 0xE404
                {
                    preset[base3 + 4..base3 + 8].copy_from_slice(&0xE403_0001u32.to_le_bytes());
                    if preset[base3] != 0 && preset[base4] != 0 {
                        preset[base4] = 0;
                        preset[base4 + 1] = 0;
                    }
                }
                let _ = opengp150_core::migrate_legacy_preset_bytes(&mut preset);
                if let Some((slot_preset, slot_ctrl)) = node.bank_slot_mut(bank_idx) {
                    *slot_preset = preset;
                    if let Some(cm) = PresetControlMap::decode(&ctrl_bytes[..ctrl_len]) {
                        *slot_ctrl = cm;
                    }
                }
                if let Some(mc) = PresetMidiConfig::decode(&midi_bytes)
                    && let Some(dst) = node.bank_midi_cfgs_mut().get_mut(bank_idx)
                {
                    *dst = mc;
                }
                let decoded_scenes = opengp150_core::PresetScenes::decode(&scenes_bytes)
                    .unwrap_or_else(|| opengp150_core::PresetScenes::from_preset_bytes(&preset));
                if let Some(dst_sc) = node.bank_scenes_mut().get_mut(bank_idx) {
                    *dst_sc = decoded_scenes;
                }
            }
        }
        target_slot
    }

    fn stomp_targets_heavy_or_switch(node: &FwNode, slot_idx: usize) -> bool {
        let s = &node.midi_cfg.stomps[slot_idx.min(opengp150_core::midi::STOMP_SLOT_COUNT - 1)];
        s.enabled
            && s.targets.iter().any(|t| {
                if matches!(t.kind, 7 | 8) {
                    return true;
                }
                if matches!(t.kind, 1 | 2 | 3) {
                    let bslot = (t.slot as usize).min(BLOCK_COUNT - 1);
                    let eid = node.dsp.slots[bslot].effect_id;
                    return slot_is_heavy_asset_cat(eid, bslot);
                }
                false
            })
    }

    fn midi_msg_needs_muted_switch(node: &FwNode, msg: MidiMessage) -> bool {
        match msg {
            MidiMessage::ProgramChange { .. } => true,
            MidiMessage::ControlChange { ch, cc, val } => node.midi_cfg.stomps.iter().enumerate().any(|(i, s)| {
                s.enabled
                    && s.trigger_kind == 1
                    && s.trigger_num == cc
                    && opengp150_core::midi::channel_matches(s.midi_ch, ch)
                    && (s.behavior == 2 || val >= 64)
                    && stomp_targets_heavy_or_switch(node, i)
            }),
            MidiMessage::NoteOn { ch, note, vel } => {
                vel > 0
                    && node.midi_cfg.stomps.iter().enumerate().any(|(i, s)| {
                        s.enabled
                            && s.trigger_kind == 2
                            && s.trigger_num == note
                            && opengp150_core::midi::channel_matches(s.midi_ch, ch)
                            && stomp_targets_heavy_or_switch(node, i)
                    })
            }
            MidiMessage::NoteOff { ch, note, .. } => node.midi_cfg.stomps.iter().enumerate().any(|(i, s)| {
                s.enabled
                    && s.trigger_kind == 2
                    && s.behavior == 1
                    && s.trigger_num == note
                    && opengp150_core::midi::channel_matches(s.midi_ch, ch)
                    && stomp_targets_heavy_or_switch(node, i)
            }),
            _ => false,
        }
    }

    unsafe fn emit_pc_feedback_if_enabled(node: &mut FwNode, bt: &mut BtLinkState) {
        if !node.global.midi_tx_feedback {
            return;
        }
        let ch = if node.global.midi_channel == 0 {
            0
        } else {
            (node.global.midi_channel - 1) & 0x0F
        };
        let pgm = (node.active_slot.saturating_sub(1) as u8) & 0x7F;
        let msg = [0xC0 | ch, pgm];
        let _ = unsafe { usb1::send_midi_short(&msg) };
        if bt.link_up && !node.bulk.is_active() && !node.bulk_commit_pending {
            let _ = bt.queue_ble_midi_tx(&msg);
        }
        node.midi_router.usb_tx_cnt = node.midi_router.usb_tx_cnt.wrapping_add(1);
    }

    unsafe fn send_midi_outcome_feedback(bt: &mut BtLinkState, outcome: &MidiProcessOutcome) {
        let len = (outcome.feedback_len as usize).min(3);
        if len > 0 {
            let msg = &outcome.feedback[..len];
            let _ = unsafe { usb1::send_midi_short(msg) };
            if bt.link_up {
                let _ = bt.queue_ble_midi_tx(msg);
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    unsafe fn apply_midi_outcome_side_effects(
        node: &mut FwNode,
        bt: &mut BtLinkState,
        panel: &mut PanelUiState,
        pending_bank_save: &mut Option<(u16, u32)>,
        global_save_due_ms: &mut Option<u32>,
        ui_dirty: &mut bool,
        full_clear_next: &mut bool,
        now_ms: u32,
        prev_fs_mode: u8,
        outcome: &MidiProcessOutcome,
    ) {
        if outcome.switched_preset {
            let sel = (panel.selected_block as usize).min(BLOCK_COUNT - 1);
            let eid = unsafe { with_irq_off(|| node.dsp.slots[sel].effect_id) };
            sync_panel_param_menu_eid(panel, eid, false);
            *global_save_due_ms = Some(now_ms.wrapping_add(500));
        }
        if node.global.footswitch_mode != prev_fs_mode {
            panel.page = match node.global.footswitch_mode {
                1 => lpspi::UiPage::StompGig,
                4 => lpspi::UiPage::SetlistDeck,
                _ if node.global.startup_view == opengp150_core::STARTUP_VIEW_CUSTOM => {
                    lpspi::UiPage::CustomMain
                }
                _ => lpspi::UiPage::Home,
            };
            panel.nav.sync_main_page(panel.page);
            panel.param_editing = false;
            *full_clear_next = true;
            *global_save_due_ms = Some(now_ms.wrapping_add(500));
        } else if outcome.dirty_global {
            *global_save_due_ms = Some(now_ms.wrapping_add(500));
        }
        if outcome.dirty_preset {
            *pending_bank_save = Some((node.active_slot, now_ms.wrapping_add(600)));
        }
        if outcome.need_ui_redraw {
            *ui_dirty = true;
        }
        unsafe { send_midi_outcome_feedback(bt, outcome) };
    }

    #[allow(clippy::too_many_arguments)]
    unsafe fn handle_midi_msg(
        node: &mut FwNode,
        bt: &mut BtLinkState,
        panel: &mut PanelUiState,
        pending_bank_save: &mut Option<(u16, u32)>,
        global_save_due_ms: &mut Option<u32>,
        ui_dirty: &mut bool,
        full_clear_next: &mut bool,
        now_ms: u32,
        transport: MidiTransport,
        msg: MidiMessage,
    ) {
        let (will_switch, prev_fs_mode) = unsafe {
            with_irq_off(|| (midi_msg_needs_muted_switch(node, msg), node.global.footswitch_mode))
        };
        if will_switch {
            unsafe {
                flush_pending_bank_save(node, pending_bank_save);
                begin_preset_switch(node);
            }
        }
        let outcome = if will_switch {
            node.process_midi_message(transport, msg, now_ms)
        } else {
            unsafe { with_irq_off(|| node.process_midi_message(transport, msg, now_ms)) }
        };
        if will_switch || outcome.switched_preset {
            unsafe { finish_switch_fade_in(node) };
        }
        unsafe {
            apply_midi_outcome_side_effects(
                node,
                bt,
                panel,
                pending_bank_save,
                global_save_due_ms,
                ui_dirty,
                full_clear_next,
                now_ms,
                prev_fs_mode,
                &outcome,
            );
        }
    }

    struct PanelUiState {
        page: lpspi::UiPage,
        nav: lpspi::LcdNavState,
        ext_host: opengp150_core::ext_host::HostSession,
        ext_host_cursor: u8,
        selected_block: u8,
        input_meter_level: u8,
        input_meter_peak: u8,
        input_meter_clip: bool,
        output_meter_peak: u8,
        active_knob_flash: u8,
        active_knob_flash_until_ms: u32,
        param_cursor: u8,
        param_scroll: u8,
        param_editing: bool,
        global_subpage: Option<u8>,
        global_cursor: u8,
        global_eq_cursor: u8,
        exp_cursor: u8,
        drum_cursor: u8,
        exp_pct: u8,
        exp2_pct: u8,
        exp_cal_step: u8,
        exp_cal_target: u8,
        exp_draft: opengp150_core::fw_node::ExpMenuDraft,
        save_banner: bool,
        cpu_guard_banner: bool,
        stomp_help_open: bool,
        help_page: u8,
        mode_toast_until_ms: u32,
        mode_toast_code: u8,
        tap_tempo_active: bool,
        tap_blink_on: bool,
        bt_active: bool,
        save_prev_page: lpspi::UiPage,
        save_orig_slot: u16,
        save_name: [u8; 16],
        save_cursor: u8,
        auto_trim_until_ms: u32,
        auto_trim_peak: f32,
        auto_trim_live_peak: f32,
        factory_reset_arm: bool,
        tuner_page: u8,
        looper_return_page: lpspi::UiPage,
    }

    fn apply_auto_trim_wizard(
        node: &mut FwNode,
        panel: &mut PanelUiState,
        now_ms: u32,
        global_save_due_ms: &mut Option<u32>,
    ) -> bool {
        if panel.auto_trim_peak >= 0.001 {
            let rec_db = opengp150_core::recommend_gain_calibration_db(
                panel.auto_trim_peak,
                node.global.input_level_db,
            );
            unsafe {
                with_irq_off(|| node.global.input_level_db = rec_db);
            }
            *global_save_due_ms = Some(now_ms.wrapping_add(400));
            panel.auto_trim_until_ms = 0;
            panel.mode_toast_code = 10;
            panel.mode_toast_until_ms = now_ms.wrapping_add(1200);
            panel.page = lpspi::UiPage::Home;
            true
        } else {
            panel.auto_trim_until_ms = now_ms.wrapping_add(5000);
            panel.auto_trim_peak = 0.0;
            panel.auto_trim_live_peak = 0.0;
            unsafe {
                with_irq_off(|| node.dsp.raw_adc_peak_hold_ui = 0.0);
            }
            panel.mode_toast_code = 11;
            panel.mode_toast_until_ms = now_ms.wrapping_add(1200);
            false
        }
    }

    fn sync_panel_param_menu_eid(panel: &mut PanelUiState, eid: u32, was_editing_model: bool) {
        let sel = (panel.selected_block as usize).min(BLOCK_COUNT - 1);
        let (cur, scr) = opengp150_core::clamp_menu_after_effect_change(
            eid,
            sel,
            was_editing_model,
            panel.param_cursor,
            panel.param_scroll,
            5,
        );
        panel.param_cursor = cur;
        panel.param_scroll = scr;
        if opengp150_core::is_effect_empty(eid) {
            panel.param_editing = false;
        }
    }

    fn compute_exp_pct(raw: u16, min_raw: u16, max_raw: u16) -> u8 {
        if min_raw == max_raw {
            return if raw >= max_raw { 100 } else { 0 };
        }
        if min_raw < max_raw {
            let span = (max_raw - min_raw).max(16) as u32;
            let pos = raw.saturating_sub(min_raw).min(max_raw - min_raw) as u32;
            ((pos * 100 + span / 2) / span).min(100) as u8
        } else {
            let span = (min_raw - max_raw).max(16) as u32;
            let pos = min_raw.saturating_sub(raw).min(min_raw - max_raw) as u32;
            ((pos * 100 + span / 2) / span).min(100) as u8
        }
    }

    const SAVE_CHARSET: &[u8] =
        b" ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_+/!.";

    fn step_save_char(cur: u8, delta: i8) -> u8 {
        let pos = SAVE_CHARSET.iter().position(|&c| c == cur).unwrap_or(0) as i32;
        let next = (pos + delta as i32).rem_euclid(SAVE_CHARSET.len() as i32) as usize;
        SAVE_CHARSET[next]
    }

    fn copy_preset_name_for_edit(src: &[u8]) -> [u8; 16] {
        let mut out = [b' '; 16];
        for i in 0..16.min(src.len()) {
            let c = src[i];
            if c == 0 {
                break;
            }
            out[i] = if SAVE_CHARSET.contains(&c) { c } else { b' ' };
        }
        out
    }

    fn commit_edited_preset_name(src: &[u8; 16], dst: &mut [u8]) {
        let trimmed_len = src.iter().rposition(|&c| c != b' ').map(|i| i + 1).unwrap_or(0);
        dst[..16].fill(0);
        if trimmed_len == 0 {
            dst[..16].copy_from_slice(b"OpenGP150 Preset");
        } else {
            dst[..trimmed_len].copy_from_slice(&src[..trimmed_len]);
        }
    }

    fn peak_to_meter_pct(peak: f32) -> u8 {
        if !peak.is_finite() || peak <= 0.003 {
            0
        } else if peak < 0.05 {
            ((peak - 0.003) * (30.0 / 0.047)) as u8
        } else if peak < 0.25 {
            (30.0 + (peak - 0.05) * (35.0 / 0.20)) as u8
        } else if peak < 0.71 {
            (65.0 + (peak - 0.25) * (23.0 / 0.46)) as u8
        } else {
            (88.0 + ((peak - 0.71) / 0.285).clamp(0.0, 1.0) * 12.0) as u8
        }
    }

    unsafe fn apply_headphone_jack_pins(hp_plugged: bool, hp_mode: u8) {
        unsafe {
            // Stock V1.1.1 `0xcbb0` + `0x1b544` (`cmd 0x2020`):
            // - GPIO1[22] (input): 1 = 3.5mm jack plugged in, 0 = unplugged
            // - GPIO1[27] (output): 0 = headphone jack active (plugged), 1 = unplugged
            // - GPIO2[5]  (output): 1 = TRS headphones (`hp_mode == 0`), 0 = TRRS headset (`hp_mode == 1`) or unplugged
            if hp_plugged {
                iomuxc::gpio_write_pin(iomuxc::GPIO1_BASE, 27, false);
                iomuxc::gpio_write_pin(iomuxc::GPIO2_BASE, 5, hp_mode == 0);
            } else {
                iomuxc::gpio_write_pin(iomuxc::GPIO1_BASE, 27, true);
                iomuxc::gpio_write_pin(iomuxc::GPIO2_BASE, 5, false);
            }
        }
    }

    unsafe fn read_hp_diag_flags(hp_mode: u8) -> (u8, u8) {
        unsafe {
            let hp_plugged = iomuxc::gpio_read_pin(iomuxc::GPIO1_BASE, 22);
            let hp_sw_high = iomuxc::gpio_read_pin(iomuxc::GPIO1_BASE, 27);
            let hp_trs_high = iomuxc::gpio_read_pin(iomuxc::GPIO2_BASE, 5);
            let flags = u8::from(hp_plugged)
                | (u8::from(hp_sw_high) << 1)
                | (u8::from(hp_trs_high) << 2);
            (flags, hp_mode)
        }
    }

    unsafe fn read_mute_gpio_state() -> u8 {
        unsafe {
            let g2_27 = iomuxc::gpio_read_pin(iomuxc::GPIO2_BASE, 27);
            let g2_13 = iomuxc::gpio_read_pin(iomuxc::GPIO2_BASE, 13);
            let g2_10 = iomuxc::gpio_read_pin(iomuxc::GPIO2_BASE, 10);
            let g2_4 = iomuxc::gpio_read_pin(iomuxc::GPIO2_BASE, 4);
            let g1_27 = iomuxc::gpio_read_pin(iomuxc::GPIO1_BASE, 27);
            let g2_5 = iomuxc::gpio_read_pin(iomuxc::GPIO2_BASE, 5);
            let g1_22 = iomuxc::gpio_read_pin(iomuxc::GPIO1_BASE, 22);
            0x80u8
                | u8::from(g2_27)
                | (u8::from(g2_13) << 1)
                | (u8::from(g2_10) << 2)
                | (u8::from(g2_4) << 3)
                | (u8::from(g1_27) << 4)
                | (u8::from(g2_5) << 5)
                | (u8::from(g1_22) << 6)
        }
    }

    #[allow(clippy::too_many_arguments)]
    unsafe fn apply_global_hw_pins(g: &GlobalSettings) {
        unsafe {
            // Match stock V1.1.1 `0xceb8` (`0x2ff1c..0x300a2`): GPIO2[27] controls Reverse 5V OTG boost
            // (0 = normal Charge/NoPower, 1 = Reverse 5V boost ONLY), NOT an audio unmute pin.
            iomuxc::gpio_write_pin(iomuxc::GPIO2_BASE, 27, g.usb_charge == 2);
            // Hold analog output power/unmute rails at stock `0xce74` state (`GPIO2[13]=1, GPIO2[10]=0, GPIO2[4]=0`).
            iomuxc::gpio_write_pin(iomuxc::GPIO2_BASE, 13, true);
            iomuxc::gpio_write_pin(iomuxc::GPIO2_BASE, 10, false);
            iomuxc::gpio_write_pin(iomuxc::GPIO2_BASE, 4, false);
            // Keep fixed CTRL mux (`GPIO2[20]=0, GPIO2[23]=1`),
            // switch `EXP/FS IN` mux (`GPIO2[22]=0` for Ext EXP2 `adc[2]`, `1` for Ext FS), set real TRS/TRRS switch (`GPIO2[5]`/`GPIO1[27]`),
            // and forward USB charge mode (`0=Charge`, `1=No Power`, `2=Reverse`) to LPUART5 PMU.
            iomuxc::gpio_write_pin(iomuxc::GPIO2_BASE, 20, false);
            iomuxc::gpio_write_pin(iomuxc::GPIO2_BASE, 23, true);
            let ext_exp_hw = g.ext_jack_mode == 1 || (g.ext_jack_mode != 2 && g.exp_source != 0);
            iomuxc::gpio_write_pin(iomuxc::GPIO2_BASE, 22, !ext_exp_hw);
            controls_uart::set_lpuart1_rx_enabled(g.ext_jack_mode == 2);
            let hp_plugged = iomuxc::gpio_read_pin(iomuxc::GPIO1_BASE, 22);
            apply_headphone_jack_pins(hp_plugged, g.hp_mode);
            controls_uart::set_usb_charge_mode(g.usb_charge);
            lpspi::set_backlight_brightness(g.lcd_brightness);
        }
    }

    #[unsafe(link_section = ".sdram_bss")]
    static UI_FSSD_PARAMS: StaticCell<[[f32; opengp150_core::MAX_SLOT_PARAMS]; BLOCK_COUNT]> =
        StaticCell::new([[0.0f32; opengp150_core::MAX_SLOT_PARAMS]; BLOCK_COUNT]);

    #[inline(never)]
    unsafe fn push_pending_scene_sync(node: &mut FwNode, bt: &mut BtLinkState) {
        if let Some(ev) = unsafe { with_irq_off(|| node.take_pending_scene_sync()) } {
            node.emit_scene_sync_event(&ev, |sysex| {
                let _ = unsafe { usb1::send_midi_sysex(sysex) };
                let _ = bt.queue_ble_midi_tx(sysex);
            });
        }
    }

    #[inline(never)]
    unsafe fn step_custom_quick_knobs(
        node: &mut FwNode,
        panel: &mut PanelUiState,
        targets: [u8; 3],
        knob_deltas: [i8; 3],
        now_ms: u32,
        pending_bank_save: &mut Option<(u16, u32)>,
        global_save_due_ms: &mut Option<u32>,
    ) {
        let sel = (panel.selected_block as usize).min(BLOCK_COUNT - 1);
        for k in 0..3 {
            let dk = knob_deltas[k];
            if dk == 0 {
                continue;
            }
            let target = unsafe {
                with_irq_off(|| {
                    let mut eids = [0u32; BLOCK_COUNT];
                    for i in 0..BLOCK_COUNT {
                        eids[i] = node.dsp.slots[i].effect_id;
                    }
                    lpspi::resolve_quick_knob_target(targets[k], &eids, sel)
                })
            };
            match target {
                lpspi::QuickKnobTarget::OutputVol => {
                    let next_vol = unsafe {
                        with_irq_off(|| {
                            node.global.output_vol =
                                (node.global.output_vol as i32 + dk as i32).clamp(0, 100) as u8;
                            node.global.output_vol
                        })
                    };
                    OUT_TRIM_BITS.store(((next_vol as f32) / 80.0).to_bits(), Ordering::Relaxed);
                    *global_save_due_ms = Some(now_ms.wrapping_add(600));
                }
                lpspi::QuickKnobTarget::Bpm => {
                    let packed = unsafe {
                        with_irq_off(|| {
                            let next_bpm = (node.dsp.tempo_bpm.clamp(40, 240) as i32 + dk as i32)
                                .clamp(40, 240) as u16;
                            node.set_drum_bpm(next_bpm);
                            node.dsp.tempo_bpm = next_bpm;
                            node.drum.pack_u32()
                        })
                    };
                    DRUM_STATE_PACKED.store(packed, Ordering::Release);
                }
                lpspi::QuickKnobTarget::InputDb => {
                    unsafe {
                        with_irq_off(|| {
                            node.global.input_level_db =
                                (node.global.input_level_db as i32 + dk as i32).clamp(-20, 20) as i8;
                        });
                    }
                    *global_save_due_ms = Some(now_ms.wrapping_add(600));
                }
                lpspi::QuickKnobTarget::SlotParam { slot, desc_idx } => {
                    let (old_eid, prev_ir_pref) =
                        unsafe { with_irq_off(|| (node.dsp.slots[slot].effect_id, node.global.ir_taps_pref)) };
                    let p_idx = effect_param_descs(old_eid, slot)
                        .get(desc_idx)
                        .map(|d| d.param_idx as usize)
                        .unwrap_or(usize::MAX);
                    let needs_muted = param_needs_muted_switch(old_eid, slot, p_idx);
                    if needs_muted {
                        unsafe { begin_preset_switch(node) };
                    }
                    let mut apply_one = || {
                        adjust_block_param(node, slot, desc_idx, dk);
                        node.save_active_to_bank_if_auto();
                        (node.dsp.slots[slot].effect_id, node.global.ir_taps_pref)
                    };
                    let (new_eid, new_ir_pref) = if needs_muted {
                        let e = apply_one();
                        unsafe { finish_switch_fade_in(node) };
                        e
                    } else {
                        unsafe { with_irq_off(apply_one) }
                    };
                    if new_eid != old_eid && slot == sel {
                        sync_panel_param_menu_eid(panel, new_eid, false);
                    }
                    *pending_bank_save = Some((node.active_slot, now_ms.wrapping_add(600)));
                    if new_ir_pref != prev_ir_pref {
                        *global_save_due_ms = Some(now_ms.wrapping_add(800));
                    }
                }
                lpspi::QuickKnobTarget::Absent => continue,
            }
            panel.active_knob_flash = k as u8;
            panel.active_knob_flash_until_ms = now_ms.wrapping_add(600);
        }
    }

    #[inline(never)]
    unsafe fn render_ui(
        node: &FwNode,
        usb_ok: bool,
        bootloader_mode: bool,
        full_clear: bool,
        exp_raw: u16,
        exp2_raw: u16,
        meter_level: u8,
        meter_clip: bool,
        panel: &PanelUiState,
    ) -> bool {
        let sel = (panel.selected_block as usize).min(BLOCK_COUNT - 1);
            let (
            slot,
            mut name_copy,
            active_mask,
            empty_mask,
            amp_mix_mask,
            amp_mix_active,
            order,
            cats,
            routes,
            sample_rate,
            tuner_enabled,
            tuner_mode,
            tuner_midi_note,
            tuner_octave,
            tuner_cents,
            tuner_a4_hz,
            tuner_input_src,
            tuner_offset_cents,
            tuner_flat_semitones,
            drum_enabled,
            drum_bpm,
            drum_style,
            drum_subdivision,
            drum_volume,
            drum_sync,
            selected_effect_id,
            selected_model_label,
            block_params,
            global,
            battery_pct,
            battery_charging,
            cpu_pct,
            dsp_warn,
            stomp_active_mask,
            midi_learn_active,
            clock_bpm,
            midi_cfg,
            preset_dirty,
            gr_db_x10,
            ota_pct,
            active_scene,
            looper_status,
        ) = unsafe {
            with_irq_off(|| {
                let mut nm = [0u8; 16];
                nm.copy_from_slice(&node.active_preset[0x2c..0x3c]);
                let mut cats = [0u8; BLOCK_COUNT];
                let mut amp_mix_mask = 0u16;
                let mut amp_mix_active = false;
                for i in 0..BLOCK_COUNT {
                    let eid = node.dsp.slots[i].effect_id;
                    cats[i] = effect_category_from_id(eid, i) as u8;
                    if opengp150_core::is_amp_mix_effect(eid, i) {
                        amp_mix_mask |= 1 << i;
                        if node.dsp.slots[i].enabled {
                            amp_mix_active = true;
                        }
                    }
                }
                let now_ms = TICK_MS.load(Ordering::Relaxed);
                let had_overrun = AUDIO_HAD_OVERRUN.load(Ordering::Acquire);
                let last_ov_ms = AUDIO_LAST_OVERRUN_MS.load(Ordering::Relaxed);
                let ov_hold = had_overrun && now_ms.wrapping_sub(last_ov_ms) < 1500;
                if had_overrun && !ov_hold {
                    AUDIO_HAD_OVERRUN.store(false, Ordering::Release);
                }
                let cpu_pct = node.dsp.measured_cpu_pct.clamp(0.0, 100.0) as u8;
                let warn = if node.dsp.measured_cpu_pct >= 88.0 || ov_hold {
                    2u8
                } else if node.dsp.measured_cpu_pct >= 70.0 {
                    1u8
                } else {
                    0u8
                };
                let sel_eid = node.dsp.slots[sel].effect_id;
                let sel_c = effect_category_from_id(sel_eid, sel);
                let mut model_lbl = [0u8; 24];
                if !opengp150_core::is_effect_empty(sel_eid) {
                    let src_str: &str = if let Some(ufx_slot) = opengp150_core::user_fx_slot_from_id(sel_eid) {
                    node.user_fx_slot_display_name(ufx_slot)
                } else if sel_c == 3 {
                        let nam_idx = (node.dsp.slots[sel].params[opengp150_core::NAM_SLOT_PARAM_IDX]
                            .clamp(1.0, opengp150_core::NAM_BANK as f32)
                            + 0.5) as usize;
                        node.nam_slot_display_name(nam_idx)
                    } else if sel_c == 6 {
                        let cab_idx = (node.dsp.slots[sel].params[opengp150_core::CAB_IR_SLOT_PARAM_IDX]
                            .clamp(0.0, opengp150_core::CAB_IR_BANK as f32)
                            + 0.5) as usize;
                        node.cab_slot_display_name(cab_idx)
                    } else if opengp150_core::is_amp_mix_effect(sel_eid, sel) {
                        let max_src = (7 + opengp150_core::NAM_BANK) as f32;
                        let a_idx = (node.dsp.slots[sel].params[0].clamp(0.0, max_src) + 0.5) as usize;
                        let b_idx = (node.dsp.slots[sel].params[6].clamp(0.0, max_src) + 0.5) as usize;
                        let name_a = if a_idx >= 8 {
                            node.nam_slot_display_name(a_idx - 7)
                        } else {
                            opengp150_core::model_name(4, a_idx).1
                        };
                        let name_b = if b_idx >= 8 {
                            node.nam_slot_display_name(b_idx - 7)
                        } else {
                            opengp150_core::model_name(4, b_idx).1
                        };
                        let sa = name_a.as_bytes();
                        let sb = name_b.as_bytes();
                        let ta = sa.len().min(10);
                        model_lbl[..ta].copy_from_slice(&sa[..ta]);
                        if ta + 2 < model_lbl.len() {
                            model_lbl[ta] = b'+';
                            let tb = sb.len().min(model_lbl.len() - ta - 1);
                            model_lbl[ta + 1..ta + 1 + tb].copy_from_slice(&sb[..tb]);
                        }
                        ""
                    } else {
                        let mi = opengp150_core::effect_model_from_id(sel_eid, sel);
                        opengp150_core::model_name(sel_c, mi).1
                    };
                    let sb = src_str.as_bytes();
                    let cp = sb.len().min(model_lbl.len());
                    model_lbl[..cp].copy_from_slice(&sb[..cp]);
                }
                (
                    node.active_slot,
                    nm,
                    node.dsp.active_mask(),
                    node.dsp.empty_mask(),
                    amp_mix_mask,
                    amp_mix_active,
                    node.dsp.order,
                    cats,
                    node.dsp.routes,
                    node.dsp.sample_rate,
                    node.tuner.enabled,
                    node.tuner.mode,
                    node.tuner.note_idx,
                    node.tuner.octave,
                    node.tuner.cents,
                    node.tuner.a4_hz,
                    node.tuner.input_src,
                    node.tuner.offset_cents,
                    node.tuner.flat_semitones,
                    node.drum.enabled,
                    node.drum.bpm.min(255) as u8,
                    node.drum.style,
                    node.drum.subdivision,
                    node.drum.volume,
                    node.drum.sync,
                    sel_eid,
                    model_lbl,
                    {
                        let mut bp = node.dsp.slots[sel].params;
                        if opengp150_core::model_count(sel_c) > 1
                            && !(sel_c == opengp150_core::CAT_EQ
                                && opengp150_core::EqModel::from_usize(
                                    opengp150_core::effect_model_from_id(sel_eid, sel),
                                ) == opengp150_core::EqModel::Para5Band)
                        {
                            bp[opengp150_core::MODEL_PARAM_IDX] =
                                opengp150_core::effect_model_from_id(sel_eid, sel) as f32;
                        }
                        bp
                    },
                    node.global,
                    node.battery_pct,
                    node.battery_charging,
                    cpu_pct,
                    warn,
                    node.stomp_active_mask(),
                    matches!(
                        node.midi_router.learn,
                        opengp150_core::midi::MidiLearnState::ArmedStomp { .. }
                            | opengp150_core::midi::MidiLearnState::ArmedParam { .. }
                    ),
                    if node.midi_router.clock.active {
                        node.midi_router.clock.locked_bpm
                    } else {
                        0
                    },
                    node.midi_cfg,
                    node.preset_dirty(),
                    if panel.page == lpspi::UiPage::BlockParams
                        && opengp150_core::is_dynamics_effect(sel_eid, sel)
                    {
                        ((-node.active_gr_db()).clamp(0.0, 30.0) * 10.0 + 0.5) as u16
                    } else {
                        0
                    },
                    if node.bulk.target == opengp150_core::BulkTarget::OtaApp
                        && (node.bulk.is_active()
                            || node.bulk_commit_pending
                            || node.bulk.state == opengp150_core::BulkState::ReadyToReboot)
                    {
                        Some(node.bulk.progress_pct.min(100))
                    } else {
                        None
                    },
                    node.active_scenes.active_scene,
                    node.looper_status(),
                )
            })
        };
        let ui_global = if panel.page == lpspi::UiPage::ExpMenu && panel.exp_cal_step == 0 {
            panel.exp_draft.draft
        } else {
            global
        };
        let exp1_b_active = unsafe { with_irq_off(|| node.exp1_b_active) };
        let need_all_slots = matches!(
            panel.page,
            lpspi::UiPage::StompGig
                | lpspi::UiPage::Home
                | lpspi::UiPage::CustomMain
                | lpspi::UiPage::QuickKnobMenu
                | lpspi::UiPage::BlockParams
        );
        let mut ui_eids = [0u32; BLOCK_COUNT];
        let ui_params = if need_all_slots {
            let p = unsafe { UI_FSSD_PARAMS.borrow_mut() };
            for i in 0..BLOCK_COUNT {
                ui_eids[i] = node.dsp.slots[i].effect_id;
                p[i] = node.dsp.slots[i].params;
            }
            Some(p as &[[f32; opengp150_core::MAX_SLOT_PARAMS]; BLOCK_COUNT])
        } else {
            None
        };
        let ui = lpspi::LcdUiState {
            slot,
            preset_name: &mut name_copy,
            active_mask,
            empty_mask,
            amp_mix_mask,
            amp_mix_active,
            order: &order,
            block_categories: &cats,
            block_routes: &routes,
            sample_rate,
            usb_configured: usb_ok,
            cpu_pct,
            dsp_warn,
            selected_model_label: &selected_model_label,
            tuner_enabled,
            tuner_mode,
            tuner_midi_note,
            tuner_octave,
            tuner_cents,
            tuner_a4_hz,
            tuner_input_src,
            tuner_offset_cents,
            tuner_flat_semitones,
            tuner_page: panel.tuner_page,
            drum_enabled,
            drum_bpm,
            drum_style,
            drum_subdivision,
            drum_volume,
            drum_sync,
            drum_cursor: panel.drum_cursor,
            bootloader_mode,
            page: panel.page,
            selected_block: panel.selected_block,
            selected_effect_id,
            block_params: &block_params,
            param_cursor: panel.param_cursor,
            param_scroll: panel.param_scroll,
            param_editing: panel.param_editing,
            global: &ui_global,
            usb_loop_status: USB_LOOP_STATUS.load(Ordering::Relaxed),
            usb_loop_diag: usb1::uac2_loop_diag(),
            usb_loop_send_level: peak_to_meter_pct(node.dsp.usb_loop_send_peak),
            usb_loop_send_clip: node.dsp.usb_loop_send_clip(),
            usb_loop_return_level: peak_to_meter_pct(node.dsp.usb_loop_return_peak),
            usb_loop_return_clip: node.dsp.usb_loop_return_clip(),
            ext_host: panel.ext_host.view(),
            ext_host_cursor: panel.ext_host_cursor,
            global_subpage: panel.global_subpage,
            global_cursor: panel.global_cursor,
            global_eq_cursor: panel.global_eq_cursor,
            exp_cursor: panel.exp_cursor,
            exp_pct: panel.exp_pct,
            exp_raw,
            exp2_pct: panel.exp2_pct,
            exp2_raw,
            exp_cal_step: panel.exp_cal_step,
            exp_cal_target: panel.exp_cal_target,
            exp_draft_dirty: panel.exp_draft.dirty,
            save_banner: panel.save_banner,
            bt_active: panel.bt_active,
            save_name: &panel.save_name,
            save_cursor: panel.save_cursor,
            meter_level,
            meter_clip,
            input_meter_level: panel.input_meter_level,
            input_meter_peak: panel.input_meter_peak,
            input_meter_clip: panel.input_meter_clip,
            output_meter_peak: panel.output_meter_peak,
            fssd_knobs: if let Some(params) = ui_params {
                let targets = match panel.page {
                    lpspi::UiPage::StompGig => {
                        if global.startup_view == opengp150_core::STARTUP_VIEW_CUSTOM
                            && node.custom_lcd_screen(2).screen_enabled()
                        {
                            node.custom_lcd_screen(2).knob_targets
                        } else {
                            global.fssd_quick_knobs
                        }
                    }
                    lpspi::UiPage::CustomMain => node.custom_lcd_screen(0).knob_targets,
                    lpspi::UiPage::BlockParams => node.custom_lcd_screen(1).knob_targets,
                    _ => global.home_quick_knobs,
                };
                lpspi::build_custom_quick_knobs(
                    targets,
                    global.output_vol,
                    node.dsp.tempo_bpm,
                    global.input_level_db,
                    &ui_eids,
                    params,
                    sel,
                    panel.active_knob_flash,
                )
            } else {
                [lpspi::QuickKnobView::EMPTY; 3]
            },
            active_knob_flash: panel.active_knob_flash,
            custom_lcd: match panel.page {
                lpspi::UiPage::BlockParams => node.custom_lcd_screen(1),
                lpspi::UiPage::StompGig => node.custom_lcd_screen(2),
                _ => node.custom_lcd_screen(0),
            },
            custom_eids: if matches!(
                panel.page,
                lpspi::UiPage::CustomMain
                    | lpspi::UiPage::QuickKnobMenu
                    | lpspi::UiPage::BlockParams
                    | lpspi::UiPage::StompGig
            ) {
                Some(&ui_eids)
            } else {
                None
            },
            custom_params: if matches!(
                panel.page,
                lpspi::UiPage::CustomMain | lpspi::UiPage::BlockParams | lpspi::UiPage::StompGig
            ) {
                ui_params
            } else {
                None
            },
            preset_dirty,
            gr_db_x10,
            battery_pct,
            battery_charging,
            stomp_active_mask,
            midi_learn_active,
            clock_bpm,
            midi_cfg: &midi_cfg,
            ota_pct,
            active_scene,
            looper: looper_status,
            cpu_guard_banner: panel.cpu_guard_banner,
            stomp_help_open: panel.stomp_help_open,
            help_page: panel.help_page,
            mode_toast: if panel.mode_toast_until_ms != 0 {
                Some(opengp150_core::fs_ctrl::FootswitchCtrl::mode_toast_label(panel.mode_toast_code))
            } else {
                None
            },
            tap_tempo_active: panel.tap_tempo_active,
            tap_blink_on: panel.tap_blink_on,
            exp1_b_active,
            setlist_name: {
                let li = (ui_global.active_setlist_idx as usize).min(opengp150_core::SETLIST_COUNT - 1);
                unsafe { &SETLIST_BANK.borrow_mut().lists[li].name }
            },
            setlist_song_idx: ui_global.active_song_idx,
            setlist_song_count: {
                let li = (ui_global.active_setlist_idx as usize).min(opengp150_core::SETLIST_COUNT - 1);
                unsafe { SETLIST_BANK.borrow_mut().lists[li].song_count }
            },
            setlist_now_name: {
                let li = (ui_global.active_setlist_idx as usize).min(opengp150_core::SETLIST_COUNT - 1);
                let sl = unsafe { &SETLIST_BANK.borrow_mut().lists[li] };
                let si = (ui_global.active_song_idx as usize).min(opengp150_core::SETLIST_MAX_SONGS - 1);
                &sl.songs[si].name
            },
            setlist_next_name: {
                let li = (ui_global.active_setlist_idx as usize).min(opengp150_core::SETLIST_COUNT - 1);
                let sl = unsafe { &SETLIST_BANK.borrow_mut().lists[li] };
                let cnt = sl.song_count as usize;
                if cnt > 1 {
                    let ni = ((ui_global.active_song_idx as usize) + 1) % cnt;
                    &sl.songs[ni].name
                } else {
                    b""
                }
            },
            setlist_preset_idx: {
                let li = (ui_global.active_setlist_idx as usize).min(opengp150_core::SETLIST_COUNT - 1);
                let sl = unsafe { &SETLIST_BANK.borrow_mut().lists[li] };
                let si = (ui_global.active_song_idx as usize).min(opengp150_core::SETLIST_MAX_SONGS - 1);
                sl.songs[si].preset_idx as u16
            },
            setlist_scene_idx: {
                let li = (ui_global.active_setlist_idx as usize).min(opengp150_core::SETLIST_COUNT - 1);
                let sl = unsafe { &SETLIST_BANK.borrow_mut().lists[li] };
                let si = (ui_global.active_song_idx as usize).min(opengp150_core::SETLIST_MAX_SONGS - 1);
                sl.songs[si].default_scene
            },
            auto_trim_rem_ms: if panel.auto_trim_until_ms != 0 {
                let now_t = TICK_MS.load(Ordering::Relaxed);
                if panel.auto_trim_until_ms.wrapping_sub(now_t) < 0x8000_0000 {
                    panel.auto_trim_until_ms.wrapping_sub(now_t).min(5000) as u16
                } else {
                    0
                }
            } else {
                0
            },
            auto_trim_peak: panel.auto_trim_peak,
            auto_trim_live_peak: panel.auto_trim_live_peak,
            auto_trim_rec_db: opengp150_core::recommend_gain_calibration_db(
                panel.auto_trim_peak,
                ui_global.input_level_db,
            ),
            factory_reset_arm: panel.factory_reset_arm,
        };
        unsafe { lpspi::lcd_render_status(&ui, full_clear) }
    }

    fn step_selected_in_order(order: &[u8; BLOCK_COUNT], selected: u8, delta: i8) -> u8 {
        let sel = (selected as usize).min(BLOCK_COUNT - 1) as u8;
        let cur_pos = order
            .iter()
            .position(|&s| (s as usize).min(BLOCK_COUNT - 1) as u8 == sel)
            .unwrap_or(0);
        let next_pos = ((cur_pos as i16 + delta as i16).rem_euclid(BLOCK_COUNT as i16)) as usize;
        (order[next_pos] as usize).min(BLOCK_COUNT - 1) as u8
    }

    fn move_slot_in_order(node: &mut FwNode, slot_idx: usize, delta: i8) {
        if delta == 0 {
            return;
        }
        let target = slot_idx.min(BLOCK_COUNT - 1) as u8;
        let Some(mut pos) = node
            .dsp
            .order
            .iter()
            .position(|&s| (s as usize).min(BLOCK_COUNT - 1) as u8 == target)
        else {
            return;
        };
        let dest = (pos as i16 + delta as i16).clamp(0, (BLOCK_COUNT - 1) as i16) as usize;
        while pos < dest {
            node.dsp.order.swap(pos, pos + 1);
            pos += 1;
        }
        while pos > dest {
            node.dsp.order.swap(pos, pos - 1);
            pos -= 1;
        }
        node.active_preset[0x78..0x84].copy_from_slice(&node.dsp.order);
    }

    fn adjust_block_param(node: &mut FwNode, block_idx: usize, row_idx: usize, delta: i8) {
        let slot = block_idx.min(BLOCK_COUNT - 1);
        let eid = node.dsp.slots[slot].effect_id;
        let cat = effect_category_from_id(eid, slot);
        let descs = effect_param_descs(eid, slot);
        let Some(desc) = descs.get(row_idx) else {
            return;
        };
        let ir_val = node.dsp.slots[slot].params[opengp150_core::CAB_IR_SLOT_PARAM_IDX];
        let nam_pwr_val = node.dsp.slots[slot].params[opengp150_core::NAM_PWR_AMP_PARAM_IDX];
        if opengp150_core::is_cab_param_disabled_for_ir(cat, desc.param_idx, ir_val)
            || opengp150_core::is_nam_power_param_disabled(cat, desc.param_idx, nam_pwr_val)
        {
            return;
        }
        let is_model = desc.unit == opengp150_core::ParamUnit::ModelIndex
            || desc.param_idx as usize >= opengp150_core::MAX_SLOT_PARAMS;
        let p_idx = if is_model {
            opengp150_core::MODEL_SELECT_PARAM_IDX
        } else {
            (desc.param_idx as usize).min(opengp150_core::MAX_SLOT_PARAMS - 1)
        };
        let cur = if is_model {
            opengp150_core::effect_model_from_id(eid, slot) as f32
        } else {
            node.dsp.slots[slot].params[p_idx]
        };
        let next = opengp150_core::step_param_value_with_mode(
            desc,
            cur,
            delta,
            node.global.fine_param_step,
        );
        node.set_slot_param(slot, desc.param_idx as usize, next);
    }

    fn adjust_global_item(node: &mut FwNode, item_idx: usize, delta: i8) -> bool {
        if delta == 0 {
            return false;
        }
        let d = delta as i32;
        let g = &mut node.global;
        match item_idx {
            0 => g.input_level_db = (g.input_level_db as i32 + d).clamp(-20, 20) as i8,
            1 => g.output_vol = (g.output_vol as i32 + d).clamp(0, 100) as u8,
            2 => {
                g.no_cab_left = !g.no_cab_left;
                node.dsp.no_cab_left = g.no_cab_left;
            }
            3 => {
                g.no_cab_right = !g.no_cab_right;
                node.dsp.no_cab_right = g.no_cab_right;
            }
            4 => g.usb_mode = (g.usb_mode as i32 + d).rem_euclid(4) as u8,
            5 => g.usb_audio_vol = (g.usb_audio_vol as i32 + d).clamp(0, 100) as u8,
            6 => g.usb_rec_vol = (g.usb_rec_vol as i32 + d).clamp(0, 100) as u8,
            8 => g.bt_vol = (g.bt_vol as i32 + d).clamp(0, 100) as u8,
            9 => g.midi_channel = (g.midi_channel as i32 + d).rem_euclid(17) as u8,
            10 => g.midi_in_source = (g.midi_in_source as i32 + d).rem_euclid(4) as u8,
            11 => g.midi_cc_profile = u8::from(g.midi_cc_profile == 0),
            12 => g.eq_enabled = !g.eq_enabled,
            14 => {
                g.hp_mode = u8::from(g.hp_mode == 0);
                if g.hp_mode == 0 {
                    g.trrs_mic_enabled = false;
                }
                unsafe { apply_global_hw_pins(g) };
            }
            15 => {
                g.usb_charge = (g.usb_charge as i32 + d).rem_euclid(3) as u8;
                unsafe { apply_global_hw_pins(g) };
            }
            16 => g.cpu_mode = (g.cpu_mode as i32 + d).rem_euclid(6) as u8,
            17 => {
                g.lcd_brightness = (g.lcd_brightness as i32 + d * 5).clamp(10, 100) as u8;
                unsafe { lpspi::set_backlight_brightness(g.lcd_brightness) };
            }
            18 => g.footswitch_mode = (g.footswitch_mode as i32 + d).rem_euclid(5) as u8,
            19 => g.midi_tx_feedback = !g.midi_tx_feedback,
            20 => g.midi_clock_sync = !g.midi_clock_sync,
            21 => g.auto_save_preset = !g.auto_save_preset,
            22 => g.fine_param_step = !g.fine_param_step,
            23 => g.main_out_mode = (g.main_out_mode as i32 + d).rem_euclid(3) as u8,
            29 => {
                g.trrs_mic_enabled = !g.trrs_mic_enabled;
                if g.trrs_mic_enabled {
                    g.hp_mode = 1; // Auto-switch jack to TRRS so GPIO2[5]=0 & RMT_SYS 0x001D=1 engage
                }
                unsafe { apply_global_hw_pins(g) };
            }
            30 => {
                let step = if g.fine_param_step { 1 } else { 5 };
                g.trrs_mic_vol = (g.trrs_mic_vol as i32 + d * step).clamp(0, 100) as u8;
            }
            31 => g.trrs_mic_route = (g.trrs_mic_route as i32 + d).rem_euclid(3) as u8,
            32 => {
                // Visual order: Simplified (1) -> Original (0) -> Custom (2); numeric IDs unchanged.
                const ORDER: [u8; 3] = [
                    opengp150_core::STARTUP_VIEW_SIMPLIFIED,
                    opengp150_core::STARTUP_VIEW_RIG_VIEW,
                    opengp150_core::STARTUP_VIEW_CUSTOM,
                ];
                let pos = ORDER.iter().position(|&v| v == g.startup_view).unwrap_or(0);
                g.startup_view = ORDER[(pos as i32 + d).rem_euclid(3) as usize];
            }
            34 => {
                g.fs_ab_hold_mode = u8::from(g.fs_ab_hold_mode == 0);
            }
            35..=39 => {
                let bit = 1u8 << (item_idx - 35);
                let next = g.enabled_fs_modes ^ bit;
                if (next & 0x1F) != 0 {
                    g.enabled_fs_modes = next & 0x1F;
                }
            }
            40 => {
                g.hybrid_layout = (g.hybrid_layout as i32 + d).rem_euclid(3) as u8;
            }
            41 => {
                g.adc_input_mode = (g.adc_input_mode as i32 + d).rem_euclid(3) as u8;
            }
            _ => return false,
        }
        true
    }

    #[inline(never)]
    unsafe fn step_quick_knob_menu_row(
        node: &mut FwNode,
        row: usize,
        delta: i8,
        now_ms: u32,
        global_save_due_ms: &mut Option<u32>,
    ) {
        if delta == 0 || row >= 9 {
            return;
        }
        let is_custom = unsafe {
            with_irq_off(|| {
                let mut eids = [0u32; BLOCK_COUNT];
                for i in 0..BLOCK_COUNT {
                    eids[i] = node.dsp.slots[i].effect_id;
                }
                if row < 3 {
                    let c = node.global.home_quick_knobs[row];
                    node.global.home_quick_knobs[row] =
                        lpspi::step_valid_quick_knob_target(c, delta, &eids);
                    false
                } else if row < 6 {
                    let i = row - 3;
                    let c = node.global.fssd_quick_knobs[i];
                    node.global.fssd_quick_knobs[i] =
                        lpspi::step_valid_quick_knob_target(c, delta, &eids);
                    false
                } else {
                    let i = row - 6;
                    let c = node.custom_lcd.knob_targets[i];
                    node.custom_lcd.knob_targets[i] =
                        lpspi::step_valid_quick_knob_target(c, delta, &eids);
                    node.pending_lcd_layout_save = true;
                    true
                }
            })
        };
        if !is_custom {
            *global_save_due_ms = Some(now_ms.wrapping_add(800));
        }
    }

    #[inline(never)]
    unsafe fn reset_quick_knob_menu_row(
        node: &mut FwNode,
        row: usize,
        now_ms: u32,
        global_save_due_ms: &mut Option<u32>,
    ) {
        let is_custom = unsafe {
            with_irq_off(|| match row {
                9 => {
                    node.global.home_quick_knobs = opengp150_core::DEFAULT_HOME_QUICK_KNOBS;
                    false
                }
                10 => {
                    node.global.fssd_quick_knobs = opengp150_core::DEFAULT_FSSD_QUICK_KNOBS;
                    false
                }
                11 => {
                    node.custom_lcd.knob_targets = opengp150_core::DEFAULT_FSSD_QUICK_KNOBS;
                    node.pending_lcd_layout_save = true;
                    true
                }
                _ => true,
            })
        };
        if !is_custom {
            *global_save_due_ms = Some(now_ms.wrapping_add(800));
        }
    }

    fn adjust_global_eq_item(node: &mut FwNode, item_idx: usize, delta: i8) -> bool {
        if delta == 0 {
            return false;
        }
        let d = delta as i32;
        let g = &mut node.global;
        let step_freq = |cur: u16| -> u16 {
            let step = ((cur as i32) / 14).max(2);
            (cur as i32 + d * step).clamp(20, 20000) as u16
        };
        match item_idx {
            0 => g.eq_enabled = !g.eq_enabled,
            1 => g.eq_post = !g.eq_post,
            2 => {
                let c = g.eq_low_cut_hz as i32;
                let n = if c == 0 {
                    if d > 0 { 80 } else { 0 }
                } else {
                    c + d * 10
                };
                g.eq_low_cut_hz = if n < 20 { 0 } else { n.clamp(20, 500) as u16 };
            }
            3 => {
                let c = g.eq_high_cut_hz as i32;
                let n = if c == 0 {
                    if d < 0 { 12000 } else { 2000 }
                } else {
                    c + d * 500
                };
                g.eq_high_cut_hz = if !(2000..=20000).contains(&n) {
                    0
                } else {
                    n as u16
                };
            }
            4 => g.eq_band_types ^= 1,
            5 => g.eq_bands[0].freq_hz = step_freq(g.eq_bands[0].freq_hz),
            6 => g.eq_bands[0].gain_db10 = (g.eq_bands[0].gain_db10 as i32 + d).clamp(-120, 120) as i16,
            7 => g.eq_bands[0].q_x10 = (g.eq_bands[0].q_x10 as i32 + d).clamp(3, 100) as u8,
            8 => g.eq_bands[1].freq_hz = step_freq(g.eq_bands[1].freq_hz),
            9 => g.eq_bands[1].gain_db10 = (g.eq_bands[1].gain_db10 as i32 + d).clamp(-120, 120) as i16,
            10 => g.eq_bands[1].q_x10 = (g.eq_bands[1].q_x10 as i32 + d).clamp(3, 100) as u8,
            11 => g.eq_bands[2].freq_hz = step_freq(g.eq_bands[2].freq_hz),
            12 => g.eq_bands[2].gain_db10 = (g.eq_bands[2].gain_db10 as i32 + d).clamp(-120, 120) as i16,
            13 => g.eq_bands[2].q_x10 = (g.eq_bands[2].q_x10 as i32 + d).clamp(3, 100) as u8,
            14 => g.eq_band_types ^= 2,
            15 => g.eq_bands[3].freq_hz = step_freq(g.eq_bands[3].freq_hz),
            16 => g.eq_bands[3].gain_db10 = (g.eq_bands[3].gain_db10 as i32 + d).clamp(-120, 120) as i16,
            17 => g.eq_bands[3].q_x10 = (g.eq_bands[3].q_x10 as i32 + d).clamp(3, 100) as u8,
            _ => return false,
        }
        true
    }

    fn stage_exp_panel_step(
        panel: &mut PanelUiState,
        item_idx: usize,
        delta: i8,
        exp1_raw: u16,
        exp2_raw: u16,
    ) -> bool {
        if !panel.exp_draft.step_item(item_idx, delta) {
            return false;
        }
        panel.exp_pct = compute_exp_pct(
            exp1_raw,
            panel.exp_draft.draft.exp_cal_min,
            panel.exp_draft.draft.exp_cal_max,
        );
        panel.exp2_pct = compute_exp_pct(
            exp2_raw,
            panel.exp_draft.draft.exp2_cal_min,
            panel.exp_draft.draft.exp2_cal_max,
        );
        true
    }

    unsafe fn commit_exp_panel_draft(
        node: &mut FwNode,
        panel: &mut PanelUiState,
        exp1_raw: u16,
        exp2_raw: u16,
    ) -> bool {
        unsafe {
            with_irq_off(|| {
                let pct1 = compute_exp_pct(
                    exp1_raw,
                    panel.exp_draft.draft.exp_cal_min,
                    panel.exp_draft.draft.exp_cal_max,
                );
                let pct2 = compute_exp_pct(
                    exp2_raw,
                    panel.exp_draft.draft.exp2_cal_min,
                    panel.exp_draft.draft.exp2_cal_max,
                );
                panel.exp_pct = pct1;
                panel.exp2_pct = pct2;
                let (changed, pins_changed, _) = panel.exp_draft.commit_into(node, pct1, pct2);
                if pins_changed {
                    apply_global_hw_pins(&node.global);
                }
                changed
            })
        }
    }

    unsafe fn handle_exp_confirm_button(
        node: &mut FwNode,
        panel: &mut PanelUiState,
        exp1_raw: u16,
        exp2_raw: u16,
    ) -> bool {
        let cur = panel.exp_cursor as usize;
        if cur == 6 {
            panel.exp_cal_target = 0;
            panel.exp_cal_step = 1;
            panel.param_editing = false;
            panel.exp_draft.cancel(&unsafe { with_irq_off(|| node.global) });
            false
        } else if cur == 10 {
            panel.exp_cal_target = 1;
            panel.exp_cal_step = 1;
            panel.param_editing = false;
            panel.exp_draft.cancel(&unsafe { with_irq_off(|| node.global) });
            false
        } else if cur == 16 {
            panel.exp_cal_target = 0;
            panel.exp_cal_step = 3;
            panel.param_editing = false;
            panel.exp_draft.cancel(&unsafe { with_irq_off(|| node.global) });
            false
        } else if panel.param_editing {
            panel.param_editing = false;
            unsafe { commit_exp_panel_draft(node, panel, exp1_raw, exp2_raw) }
        } else if panel.exp_draft.dirty {
            unsafe { commit_exp_panel_draft(node, panel, exp1_raw, exp2_raw) }
        } else {
            panel.param_editing = true;
            false
        }
    }

    unsafe fn apply_global_panel_step(
        node: &mut FwNode,
        panel: &mut PanelUiState,
        bt: &mut opengp150_core::bt_proto::BtLinkState,
        item_idx: usize,
        delta: i8,
    ) -> (bool, bool) {
        if delta == 0 {
            return (false, false);
        }
        if item_idx == 7 {
            panel.bt_active = !panel.bt_active;
            BT_AUDIO_ACTIVE.store(panel.bt_active, Ordering::Release);
            bt.set_bt_enabled(panel.bt_active);
            return (true, false);
        }
        let changed = unsafe { with_irq_off(|| adjust_global_item(node, item_idx, delta)) };
        if changed && matches!(item_idx, 14 | 29) {
            bt.set_trrs_mic_active(
                HP_PLUGGED_STATE.load(Ordering::Relaxed) && node.global.hp_mode == 1,
            );
        }
        if changed && item_idx == 18 && node.global.footswitch_mode == 1 {
            panel.nav.set_main_view(lpspi::UiPage::StompGig);
        }
        if changed && item_idx == 32 {
            panel.nav.set_main_view(match node.global.startup_view {
                opengp150_core::STARTUP_VIEW_SIMPLIFIED => lpspi::UiPage::StompGig,
                opengp150_core::STARTUP_VIEW_CUSTOM => lpspi::UiPage::CustomMain,
                _ => lpspi::UiPage::Home,
            });
        }
        (changed, changed)
    }

    /// Runs all clock-gating, PLL, pin-mux, early GPIO, XBARA, and FlexSPI setup strictly from ITCM
    /// so SEMC SDRAM is never fetched while SEMC clocks (`CCM_CCGR3[CG0]`) or PLLs are changing.
    #[unsafe(link_section = ".text.itcm")]
    #[inline(never)]
    unsafe fn early_hardware_init() {
        unsafe {
            iomuxc::configure_board_pins();
            // Apply early GP-150 power/codec/peripheral GPIO states matching stock init (0xce74).
            iomuxc::gpio_write_pin(iomuxc::GPIO2_BASE, 13, true);
            iomuxc::gpio_write_pin(iomuxc::GPIO2_BASE, 10, false);
            apply_global_hw_pins(&GlobalSettings::defaults());
            // Clear bootloader shift-register LEDs (active-low 74HC595 -> 0xFF = all off) right away.
            let mut sr_boot = [0u8; 1];
            controls_uart::shift_reg_exchange(&SR_ALL_OFF, &mut sr_boot);
            clocks::xbara1_init();
        }
    }

    static FLASH_QE_STATE: core::sync::atomic::AtomicU8 = core::sync::atomic::AtomicU8::new(2);

    #[unsafe(no_mangle)]
    pub unsafe extern "C" fn firmware_main() -> ! {
        unsafe {
            early_hardware_init();
            clocks::clear_sticky_boot_flags();
            edma::init();
            clocks::boot_stage_mark(0x06, BOOT_SRSR.load(Ordering::Relaxed) as u16);

            hal::init_audio_and_spi_peripherals();
            lpspi::init_lpspi1_slave();
            lpspi::init_st7789v_display();
            lpspi::reset_ui_cache();
            LCD_READY.store(true, core::sync::atomic::Ordering::Release);
            lpspi::init_backlight_pwm(75);
            lpspi::lcd_draw_boot_splash_init(opengp150_core::FW_VERSION_STR.as_bytes());
            clocks::boot_stage_mark(0x07, BOOT_SRSR.load(Ordering::Relaxed) as u16);
            lpspi::lcd_draw_boot_progress(12);
            let _ = controls_uart::init_adc_and_etc();
            lpspi::lcd_draw_boot_progress(25);
            controls_uart::init_encoders();
            lpspi::lcd_draw_boot_progress(38);
            let _ = controls_uart::init_uarts();
            lpspi::lcd_draw_boot_progress(48);
            clocks::pit_init(24_000); // 1 kHz tick (PERCLK_CLK_SEL=1 -> 24 MHz osc_clk / 1, stock 0x1ee6c)

            let node = FW_NODE.borrow_mut();
            let rx = SYSEX_RX.borrow_mut();
            let ble_rx = BLE_SYSEX_RX.borrow_mut();
            let bt = BT_LINK.borrow_mut();
            let sysex_buf = SYSEX_FRAME_BUF.borrow_mut();
            let _ = FLASH_QE_STATE.load(core::sync::atomic::Ordering::Relaxed);
            lpspi::lcd_draw_boot_progress(60);
            node.seed_opening_preset = true;
            node.init_defaults();
            // Keep wet DSP bus at full studio level for USB capture; physical Master knob scales DAC only.
            node.dsp.skip_output_vol_in_dsp = true;
            node.attach_ota_stage_buf(OTA_STAGE_BUF.borrow_mut());
            node.looper.init_defaults();
            if hal::detect_sdram_mib() >= 64 {
                let upper_r = core::slice::from_raw_parts_mut(
                    0x8200_0000usize as *mut i16,
                    opengp150_core::looper::LOOPER_MAX_SAMPLES,
                );
                let undo_r = core::slice::from_raw_parts_mut(
                    0x8310_0000usize as *mut i16,
                    2_160_000,
                );
                node.attach_looper_buffers(
                    SDRAM_LOOPER_BUF_L.borrow_mut(),
                    Some(upper_r),
                    Some(SDRAM_LOOPER_UNDO_L.borrow_mut()),
                    Some(undo_r),
                );
            } else {
                node.attach_looper_buffers(
                    SDRAM_LOOPER_BUF_L.borrow_mut(),
                    None,
                    Some(SDRAM_LOOPER_UNDO_L.borrow_mut()),
                    None,
                );
            }
            node.hw_deferred_bulk_flash = true;
            node.defer_nam_prewarm = true;
            init_setlist_bank_from_flash(node);
            bt.init_defaults();
            let target_slot = restore_from_nor_flash(node);
            {
                let mut raw_fault = [0u8; opengp150_core::FAULT_DUMP_WIRE_LEN];
                let mb = CRASH_MAILBOX_ADDR as *const u8;
                for i in 0..raw_fault.len() {
                    raw_fault[i] = read_volatile(mb.add(i));
                }
                if let Some(mut rec) = opengp150_core::FaultDumpRecord::decode(&raw_fault) {
                    rec.flags |= opengp150_core::FAULT_FLAG_PERSISTED;
                    rec.encode(&mut raw_fault);
                    node.last_fault = raw_fault;
                    let _ = flexspi::save_crash_dump(&raw_fault);
                    write_volatile(CRASH_MAILBOX_ADDR as *mut u32, 0);
                    clean_dcache_line_itcm(CRASH_MAILBOX_ADDR as u32);
                } else if flexspi::load_crash_dump(&mut raw_fault)
                    && opengp150_core::FaultDumpRecord::decode(&raw_fault).is_some()
                {
                    node.last_fault = raw_fault;
                }
            }
            lpspi::lcd_draw_boot_progress(75);
            node.switch_preset(target_slot);
            if node.dsp.nam.loaded && !node.dsp.nam.prewarmed {
                if node.dsp.nam.is_a2_lite {
                    node.dsp.nam.prewarm_a2_lite_instant();
                } else {
                    let (d, l) = node.active_nam_knobs();
                    node.dsp.nam.begin_async_prewarm(d, l);
                    while !node.dsp.nam.step_async_prewarm(256) {}
                }
            }
            {
                let nb = node.dsp.nam_b_mut();
                if nb.loaded && !nb.prewarmed {
                    if nb.is_a2_lite {
                        nb.prewarm_a2_lite_instant();
                    } else {
                        nb.begin_async_prewarm(50.0, 50.0);
                        while !nb.step_async_prewarm(256) {}
                    }
                }
            }
            node.dsp.cab_nam_prewarm_if_needed();
            lpspi::lcd_draw_boot_progress(86);
            node.flash_diag = flexspi::flash_diag_bytes();
            apply_global_hw_pins(&node.global);
            const HW_SAMPLE_RATE: u32 = 48_000;
            const HW_MCLK_HZ: u32 = 24_576_000;
            node.dsp.set_sample_rate(HW_SAMPLE_RATE);
            BT_ALIGNER.borrow_mut().reset();
            DRUM_ENGINE.borrow_mut().reset(HW_SAMPLE_RATE);
            let mut hp_plugged_stable = iomuxc::gpio_read_pin(iomuxc::GPIO1_BASE, 22);
            HP_PLUGGED_STATE.store(hp_plugged_stable, Ordering::Relaxed);
            bt.trrs_mic_active = hp_plugged_stable && node.global.hp_mode == 1;
            let mut hp_debounce_cnt: u8 = 0;
            let mut last_hp_mode: u8 = node.global.hp_mode;
            clocks::set_audio_pll_rate(HW_SAMPLE_RATE);
            let mut codec_status = sai_codec::init_codecs(
                clocks::current_cpu_hz(),
                HW_MCLK_HZ,
                HW_SAMPLE_RATE,
                true,
            );
            // Match stock V1.1.1 (SAI1 slave) whenever ES7243E/ES7243 ACK'd; otherwise drive clocks from SAI1.
            let mut sai_master_mode =
                !codec_status.es7243e_found && !codec_status.es7243_alt_found;
            let mut audio_recoveries: u8 = 0;
            sai_codec::init_sai1_i2s(HW_MCLK_HZ, HW_SAMPLE_RATE, true, sai_master_mode);
            {
                let dma_tx = DMA_TX_BUF.borrow_mut();
                let dma_rx = DMA_RX_BUF.borrow_mut();
                dma_tx.fill(0);
                dma_rx.fill(0);
                sai_codec::start_sai1_edma(
                    dma_tx.as_ptr(),
                    dma_rx.as_mut_ptr(),
                    DMA_TX_WORDS as u16,
                    DMA_RX_WORDS as u16,
                );
            }
            // Wait 10 ms for SAI1 BCLK/LRCK to stabilize, then re-assert & read back ES8156 automute OFF.
            lpspi::delay_ms(10);
            let (ver_r12, ver_r13) = sai_codec::verify_disable_dac_automute(clocks::current_cpu_hz());
            if ver_r12 != 0xFF {
                codec_status.es8156_reg12 = ver_r12;
            }
            if ver_r13 != 0xFF {
                codec_status.es8156_reg13 = ver_r13;
            }
            let (hp_flags, hp_mode_diag) = read_hp_diag_flags(node.global.hp_mode);
            node.codec_regs = [
                codec_status.es8156_reg12,
                codec_status.es8156_reg13,
                codec_status.adc_pga_reg,
                codec_status.adc_ctl1_reg,
            ];
            node.mute_gpio_state = read_mute_gpio_state();
            node.audio_diag = sai_codec::audio_hw_diag_bytes(
                codec_status,
                sai_master_mode,
                audio_recoveries,
                hp_flags,
                hp_mode_diag,
                0,
            );
            // Priority 2 for SAI1 1.33 ms audio block ISR so USB_OTG1 (priority 1) can service 125 us ISO uframes.
            USB_LOOP_MODE.store(node.global.usb_mode == opengp150_core::USB_MODE_FX_LOOP, Ordering::Relaxed);
            USB_REC_GAIN_BITS.store(usb_rec_vol_to_gain(node.global.usb_rec_vol).to_bits(), Ordering::Relaxed);
            ADC_INPUT_MODE_ATOM.store(node.global.adc_input_mode, Ordering::Relaxed);
            hal::nvic_enable_irq(10, 2, 0);
            clocks::boot_stage_mark(0x08, BOOT_SRSR.load(Ordering::Relaxed) as u16);
            lpspi::lcd_draw_boot_progress(92);
            usb1::init();
            lpspi::lcd_draw_boot_progress(96);
            // The stock USB bootloader jumps into firmware with PRIMASK=1; enable IRQs so PIT/USB/UART run.
            core::arch::asm!("cpsie i", options(nomem, nostack));
            let srsr_now = BOOT_SRSR.load(Ordering::Relaxed);
            clocks::boot_stage_mark(0x0F, srsr_now as u16);
            let cur_lpgpr = 0xB00F_0000 | (srsr_now & 0xFFFF);
            node.boot_diag[0..4].copy_from_slice(&BOOT_PREV_LPGPR.load(Ordering::Relaxed).to_le_bytes());
            node.boot_diag[4..8].copy_from_slice(&cur_lpgpr.to_le_bytes());
            node.boot_diag[8..12].copy_from_slice(&srsr_now.to_le_bytes());
            node.boot_diag[12..16].copy_from_slice(&BOOT_ENTRY_FLAGS.load(Ordering::Relaxed).to_le_bytes());
            lpspi::lcd_draw_boot_progress(100);
            clocks::configure_wfi_run_mode();
            clocks::tempmon_init();
            clocks::gate_unused_peripherals();
            let _ = clocks::set_display_budget_for_mode(node.global.cpu_mode, 864);
            node.dsp.cpu_mhz = clocks::current_cpu_mhz();
            node.dsp.die_temp_c = clocks::tempmon_read_celsius();

            controls_uart::set_usb_charge_mode(node.global.usb_charge);
            let _ = controls_uart::pmu_service_10ms(1);
            let init_chg_pin = controls_uart::read_charger_ic_active();
            let init_adc = controls_uart::read_adc_etc_channels();
            let mut bat_trim = controls_uart::BatAdcTrimFilter::new(init_adc[6]);
            let mut bat_smoothed = bat_trim.prime_burst(&TICK_MS);
            let mut bat_tracker = opengp150_core::pmu::BatterySocTracker::new();
            let _ = clocks::take_clock_step_event();
            let init_pmu = controls_uart::pmu_ext_diag();
            let init_mv = controls_uart::battery_mv_from_adc(bat_smoothed);
            let init_blk = with_irq_off(|| node.dsp.blocks_processed);
            let init_dt_ms = bat_tracker.dt_ms_from_audio_blocks(init_blk, 10);
            let init_pct = bat_tracker.update(
                init_mv,
                None,
                controls_uart::pmu_status_seen(),
                (init_pmu.flags & 0x01) != 0,
                (init_pmu.flags & 0x08) != 0,
                (init_pmu.flags & 0x10) != 0,
                (init_pmu.flags & 0x04) != 0,
                init_chg_pin,
                init_dt_ms,
                1,
            );
            node.battery_charging = bat_tracker.is_actively_charging();
            node.battery_pct = init_pct;
            node.bat_adc_raw = bat_smoothed;
            node.bat_mv = init_mv;
            node.pmu_chg_state = bat_tracker.chg_state as u8;
            node.pmu_raw_soc = bat_tracker.raw_soc_pct;
            node.pmu_ocv_mv = bat_tracker.last_ocv_mv;
            node.pmu_filt_mv = bat_tracker.filt_mv_u16();
            node.pmu_chg_ma = opengp150_core::pmu::CHG_MA_UNAVAILABLE;
            DRUM_STATE_PACKED.store(node.drum.pack_u32(), Ordering::Release);
            BT_GAIN_BITS.store(0, Ordering::Release);
            USB_PB_GAIN_BITS.store(
                ((node.global.usb_audio_vol.min(100) as f32) * 0.01).to_bits(),
                Ordering::Release,
            );
            OUT_TRIM_BITS.store(
                ((node.global.output_vol.min(100) as f32) / 80.0).to_bits(),
                Ordering::Release,
            );
            BT_AUDIO_ACTIVE.store(false, Ordering::Release);
            controls_uart::set_panel_led(false);
            let boot_nav = lpspi::LcdNavState::new_for_boot(
                node.global.startup_view,
                node.global.footswitch_mode,
            );
            let mut panel = PanelUiState {
                page: boot_nav.main_view,
                nav: boot_nav,
                ext_host: opengp150_core::ext_host::HostSession::new(),
                ext_host_cursor: 0,
                selected_block: 3, // NAM default focus
                input_meter_level: 0,
                input_meter_peak: 0,
                input_meter_clip: false,
                output_meter_peak: 0,
                active_knob_flash: 0xFF,
                active_knob_flash_until_ms: 0,
                param_cursor: 0,
                param_scroll: 0,
                param_editing: false,
                global_subpage: None,
                global_cursor: 0,
                global_eq_cursor: 0,
                exp_cursor: 0,
                drum_cursor: 0,
                exp_pct: compute_exp_pct(
                    init_adc[1],
                    node.global.exp_cal_min,
                    node.global.exp_cal_max,
                ),
                exp2_pct: compute_exp_pct(
                    init_adc[2],
                    node.global.exp2_cal_min,
                    node.global.exp2_cal_max,
                ),
                exp_cal_step: 0,
                exp_cal_target: 0,
                exp_draft: {
                    let mut d = opengp150_core::fw_node::ExpMenuDraft::new();
                    d.begin(&node.global);
                    d
                },
                save_banner: false,
                cpu_guard_banner: false,
                stomp_help_open: false,
                help_page: 0,
                mode_toast_until_ms: 0,
                mode_toast_code: 0,
                tap_tempo_active: false,
                tap_blink_on: false,
                bt_active: false,
                save_prev_page: lpspi::UiPage::Home,
                save_orig_slot: node.active_slot,
                save_name: copy_preset_name_for_edit(&node.active_preset[0x2c..0x3c]),
                save_cursor: 0,
                auto_trim_until_ms: 0,
                auto_trim_peak: 0.0,
                auto_trim_live_peak: 0.0,
                factory_reset_arm: false,
                tuner_page: 0,
                looper_return_page: boot_nav.main_view,
            };
            let mut lcd_flush_pending = render_ui(
                node,
                usb1::is_configured(),
                false,
                true,
                init_adc[1],
                init_adc[2],
                0,
                false,
                &panel,
            );

            let mut sysex_len = 0usize;
            let mut in_sysex = false;

            // Unified MIDI parsers per hardware transport
            let mut usb_midi_parser = MidiByteParser::new();
            let mut ble_midi_parser = MidiByteParser::new();
            let mut trs_midi_parser = MidiByteParser::new();

            // Panel & UI timing state
            let mut last_poll_ms = 0u32;
            let mut last_ui_ms = 0u32;
            let mut last_usb_ok = usb1::is_configured();
            let mut ui_dirty = false;
            let mut passive_ui_dirty = false;
            let mut full_clear_next = false;
            let mut init_sr = [0u8; 1];
            controls_uart::shift_reg_exchange(&[0xFF], &mut init_sr);
            let init_sw = ((controls_uart::read_discrete_switches() as u16) << 8)
                | (((!init_sr[0]) & 0x3F) as u16);
            let mut prev_sw = init_sw;
            let mut stable_sw = init_sw;
            let mut master_smoothed = init_adc[0];
            // Force the physical MASTER knob position to take effect on the very first scan,
            // otherwise the boot default (80%) stays active until the knob is moved.
            let mut last_master_raw = if master_smoothed > 2048 { 0 } else { 4095 };
            let mut master_moved = true;
            let mut last_seen_output_vol = node.global.output_vol;
            let mut exp_smoothed = init_adc[1];
            let mut last_exp_raw = exp_smoothed;
            let mut exp2_smoothed = init_adc[2];
            let mut last_exp2_raw = exp2_smoothed;
            let mut enc_filters = [opengp150_core::EncoderFilter::default(); 4];
            let mut toe_detector = opengp150_core::fw_node::ExpToeDetector::new();
            let mut last_scene_seen = node.active_scenes.active_scene;
            let mut scene_led_flash_until_ms: u32 = 0;
            let mut fs_ctrl = opengp150_core::fs_ctrl::FootswitchCtrl::new();
            let mut fs_b_flash_until_ms: u32 = 0;
            let mut global_save_due_ms: Option<u32> = None;
            let mut pending_bank_save: Option<(u16, u32)> = None;
            let mut save_banner_until: u32 = 0;
            let mut cpu_guard_until_ms: u32 = 0;
            let mut last_looper_ui_ms: u32 = 0;
            let mut last_gain_cal_ui_ms: u32 = 0;
            let mut meter_env: f32 = 0.0;
            let mut in_meter_env: f32 = 0.0;
            let mut in_peak_hold: u8 = 0;
            let mut in_peak_hold_until_ms: u32 = 0;
            let mut out_peak_hold: u8 = 0;
            let mut out_peak_hold_until_ms: u32 = 0;
            let mut in_clip_until_ms: u32 = 0;
            let mut in_clip_latched = false;
            let mut meter_clip_until_ms: u32 = 0;
            let mut meter_clip_latched = false;
            let mut meter_level_pct: u8 = 0;
            let mut last_gr_x10: u16 = 0;
            let mut last_meter_ms: u32 = 0;
            let mut last_tuner_ms: u32 = 0;
            let mut tuner_miss_cnt: u8 = 0;
            let mut last_pmu_poll_ms: u32 = 0;
            let mut last_audio_wd_ms: u32 = 0;
            let mut last_audio_blocks: u32 = 0;
            let mut audio_stall_ticks: u8 = 0;
            let mut resync_cooldown_until_ms: u32 = 0;
            let mut overload_recovery_armed = false;
            let mut last_dsp_warn: u8 = 0;
            let mut last_cpu_bar_px: u8 = 0;
            let mut edit_press_ms: Option<u32> = None;
            let mut edit_hold_triggered = false;
            let mut drum_press_ms: Option<u32> = None;
            let mut drum_hold_triggered = false;
            let mut dvfs_target_mhz: u16 = clocks::current_cpu_mhz();
            let mut dvfs_last_eval_ms: u32 = 0;
            let mut dvfs_down_streak: u16 = 0;
            let mut dvfs_prev_overruns: u16 = 0;
            let mut dvfs_prev_recoveries: u8 = 0;
            let mut dvfs_thermal_cap: u16 = 864;
            let mut dvfs_last_blk: u32 = with_irq_off(|| node.dsp.blocks_processed);
            let mut dvfs_last_mode: u8 = node.global.cpu_mode;
            let mut bulk_muted_audio = false;
            let mut ota_reboot_due_ms: Option<u32> = None;
            let mut loop_guard_cleared = false;

            loop {
                let mut did_work = false;
                let now_loop_ms = TICK_MS.load(Ordering::Relaxed);
                ADC_INPUT_MODE_ATOM.store(node.global.adc_input_mode, Ordering::Relaxed);
                if !loop_guard_cleared && now_loop_ms >= 15_000 {
                    write_volatile(CRASH_LOOP_ADDR as *mut u32, 0);
                    clean_dcache_line_itcm(CRASH_LOOP_ADDR as u32);
                    loop_guard_cleared = true;
                }
                if node.clear_fault_requested {
                    node.clear_fault_requested = false;
                    let _ = flexspi::clear_crash_dump();
                    write_volatile(CRASH_MAILBOX_ADDR as *mut u32, 0);
                    clean_dcache_line_itcm(CRASH_MAILBOX_ADDR as u32);
                    node.last_fault = [0u8; opengp150_core::FAULT_DUMP_WIRE_LEN];
                }
                if node.pending_exp_disengage_mask != 0 {
                    with_irq_off(|| node.drain_pending_exp_disengage());
                }
                if panel.page == lpspi::UiPage::AutoTrimWizard {
                    let (pk_hold, pk_cur) = with_irq_off(|| {
                        let h = node.dsp.raw_adc_peak_hold_ui;
                        node.dsp.raw_adc_peak_hold_ui = 0.0;
                        (h, node.dsp.raw_adc_peak)
                    });
                    let live_sample = pk_hold.max(pk_cur);
                    if live_sample.is_finite() {
                        panel.auto_trim_live_peak =
                            live_sample.max(panel.auto_trim_live_peak * 0.90);
                    }
                    if panel.auto_trim_until_ms != 0 {
                        if live_sample.is_finite() && live_sample > panel.auto_trim_peak {
                            panel.auto_trim_peak = live_sample;
                        }
                        if now_loop_ms.wrapping_sub(panel.auto_trim_until_ms) < 0x8000_0000 {
                            panel.auto_trim_until_ms = 0;
                            ui_dirty = true;
                        }
                    }
                    if now_loop_ms.wrapping_sub(last_gain_cal_ui_ms) >= 60 {
                        last_gain_cal_ui_ms = now_loop_ms;
                        passive_ui_dirty = true;
                    }
                }
                if node.bulk_reboot_requested
                    || ota_reboot_due_ms
                        .is_some_and(|due| now_loop_ms.wrapping_sub(due) < 0x8000_0000)
                {
                    // Clickless audio cut-off before resetting into the newly flashed firmware.
                    MUTED_ZERO_BLOCKS.store(0, Ordering::Release);
                    SWITCH_STATE.store(SW_MUTED_LOADING, Ordering::Release);
                    let mute_wait = TICK_MS.load(Ordering::Relaxed);
                    while MUTED_ZERO_BLOCKS.load(Ordering::Acquire) < 2
                        && TICK_MS.load(Ordering::Relaxed).wrapping_sub(mute_wait) < 15
                    {
                        core::hint::spin_loop();
                    }
                    DMA_TX_BUF.borrow_mut().fill(0);
                    sai_codec::stop_audio_and_mute_dac((clocks::current_cpu_mhz() as u32) * 1_000_000);
                    controls_uart::set_panel_led(false);
                    let _ = render_ui(
                        node,
                        usb1::is_configured(),
                        false,
                        false,
                        exp_smoothed,
                        exp2_smoothed,
                        0,
                        false,
                        &panel,
                    );
                    while lpspi::lcd_flush_pending_slice() {}
                    let drain_start = TICK_MS.load(Ordering::Relaxed);
                    while TICK_MS.load(Ordering::Relaxed).wrapping_sub(drain_start) < 180 {
                        flush_tx_links(bt);
                        core::hint::spin_loop();
                    }
                    usb1::detach_bus();
                    let detach_start = TICK_MS.load(Ordering::Relaxed);
                    while TICK_MS.load(Ordering::Relaxed).wrapping_sub(detach_start) < 60 {
                        flush_tx_links(bt);
                        core::hint::spin_loop();
                    }
                    clocks::system_reset_into_app();
                }

                // 0) Reboot into stock GP-150 USB bootloader if host requested firmware update or user triggered DFU.
                if usb1::bootloader_reboot_requested() || node.fw_status.state == 1 {
                    // 1) Fade/ramp DSP audio cleanly to digital zero before stopping DMA/DAC.
                    MUTED_ZERO_BLOCKS.store(0, Ordering::Release);
                    SWITCH_STATE.store(SW_MUTED_LOADING, Ordering::Release);
                    let mute_wait = TICK_MS.load(Ordering::Relaxed);
                    while MUTED_ZERO_BLOCKS.load(Ordering::Acquire) < 2
                        && TICK_MS.load(Ordering::Relaxed).wrapping_sub(mute_wait) < 15
                    {
                        core::hint::spin_loop();
                    }
                    DMA_TX_BUF.borrow_mut().fill(0);
                    // 2) Hardware mute ES8156 DAC and halt SAI1 eDMA + I2S clocks completely.
                    sai_codec::stop_audio_and_mute_dac((clocks::current_cpu_mhz() as u32) * 1_000_000);
                    // 3) Show clear DFU + AUDIO MUTED confirmation on panel LEDs and LCD.
                    controls_uart::set_panel_led(false);
                    let _ = render_ui(
                        node,
                        usb1::is_configured(),
                        true,
                        true,
                        exp_smoothed,
                        exp2_smoothed,
                        0,
                        false,
                        &panel,
                    );
                    while lpspi::lcd_flush_pending_slice() {}
                    usb1::flush_midi_tx(400_000);
                    lpspi::delay_ms(300);
                    usb1::detach_bus();
                    lpspi::delay_ms(100);
                    clocks::reboot_to_bootloader();
                }

                // 1) Keep GP-150 DSP sample rate locked to the fixed 24.576 MHz external crystal (48 kHz only).
                if node.dsp.sample_rate != HW_SAMPLE_RATE {
                    with_irq_off(|| {
                        node.dsp.set_sample_rate(HW_SAMPLE_RATE);
                    });
                    ui_dirty = true;
                }

                // 2) Service JieLi (U12) Bluetooth Audio + BLE MIDI over LPSPI1 Slave DMA.
                let now_tick_fast = TICK_MS.load(Ordering::Relaxed);
                let mut rx_dma = [0u8; opengp150_core::bt_proto::LPSPI1_DMA_FRAME_LEN];
                let ble_burst = if bt.ble_connected { 8 } else { 4 };
                let ble_batch = BLE_SYX_BATCH.borrow_mut();
                for _ in 0..ble_burst {
                    if !lpspi::lpspi1_service(now_tick_fast, bt, &mut rx_dma) {
                        break;
                    }
                    did_work = true;
                    let mut raw_midi = [0u8; 64];
                    let mut raw_midi_len = 0usize;
                    let mut syx_cnt = 0usize;
                    let _ = bt.on_rx_dma_frame_raw(
                        &rx_dma,
                        |b| {
                            if raw_midi_len < raw_midi.len() {
                                raw_midi[raw_midi_len] = b;
                                raw_midi_len += 1;
                            }
                        },
                        |ble_syx| {
                            if syx_cnt < 4 && ble_syx.len() <= 512 {
                                ble_batch.0[syx_cnt][..ble_syx.len()].copy_from_slice(ble_syx);
                                ble_batch.1[syx_cnt] = ble_syx.len();
                                syx_cnt += 1;
                            }
                        },
                    );
                    for &b in &raw_midi[..raw_midi_len] {
                        if let Some(msg) = ble_midi_parser.feed_byte(b) {
                            handle_midi_msg(
                                node,
                                bt,
                                &mut panel,
                                &mut pending_bank_save,
                                &mut global_save_due_ms,
                                &mut ui_dirty,
                                &mut full_clear_next,
                                now_tick_fast,
                                MidiTransport::Ble,
                                msg,
                            );
                        }
                    }
                    for syx_i in 0..syx_cnt {
                        let syx_len = ble_batch.1[syx_i];
                        let syx_slice = &ble_batch.0[syx_i][..syx_len];
                        process_sysex_frame_on_link(
                            node,
                            ble_rx,
                            bt,
                            &mut panel,
                            syx_slice,
                            true,
                            &mut pending_bank_save,
                            &mut global_save_due_ms,
                            &mut ui_dirty,
                            &mut full_clear_next,
                            now_tick_fast,
                        );
                    }
                }
                with_irq_off(|| {
                    node.spi_tx_frames = bt.tx_frames;
                    node.spi_rx_frames = bt.rx_frames;
                });

                // Yielded sector-by-sector flash commit for bulk asset uploads & staged OTA (1 sector/turn).
                let bulk_busy_now = node.bulk.is_active() || node.bulk_commit_pending;
                if bulk_busy_now && !bulk_muted_audio {
                    begin_preset_switch(node);
                    bulk_muted_audio = true;
                }
                if node.bulk_commit_pending {
                    let step_ms = TICK_MS.load(Ordering::Relaxed);
                    if step_yielded_bulk_flash(node, bt, step_ms, &mut ota_reboot_due_ms) {
                        did_work = true;
                        ui_dirty = true;
                        flush_tx_links(bt);
                    }
                }
                if !node.bulk.is_active()
                    && !node.bulk_commit_pending
                    && bulk_muted_audio
                    && node.bulk.state != opengp150_core::BulkState::ReadyToReboot
                {
                    finish_switch_fade_in(node);
                    bulk_muted_audio = false;
                }

                // 3) Audio I/O runs deterministically in `DMA10_DMA26_IRQHandler` (SAI1 RX/TX ping-pong).
                if AUDIO_RESYNC_REQ.swap(false, Ordering::AcqRel) {
                    overload_recovery_armed = true;
                    if now_tick_fast.wrapping_sub(resync_cooldown_until_ms) < 0x8000_0000
                        || resync_cooldown_until_ms == 0
                    {
                        force_resync_sai1_edma();
                        audio_recoveries = audio_recoveries.saturating_add(1);
                        resync_cooldown_until_ms = now_tick_fast.wrapping_add(120);
                        did_work = true;
                    }
                } else if overload_recovery_armed {
                    let had_ov = AUDIO_HAD_OVERRUN.load(Ordering::Acquire);
                    let last_ov = AUDIO_LAST_OVERRUN_MS.load(Ordering::Relaxed);
                    let cpu_now = with_irq_off(|| node.dsp.measured_cpu_pct);
                    if cpu_now < 80.0
                        && (!had_ov || now_tick_fast.wrapping_sub(last_ov) >= 150)
                    {
                        force_resync_sai1_edma();
                        audio_recoveries = audio_recoveries.saturating_add(1);
                        overload_recovery_armed = false;
                        did_work = true;
                    }
                }

                // 4) Poll USB-MIDI SysEx & Channel PC/CC/Clock stream -> FwSysExReceiver / MidiRouter.
                while let Some(b) = usb1::poll_midi_rx_byte() {
                    did_work = true;
                    if b >= 0xF8 {
                        if let Some(msg) = usb_midi_parser.feed_byte(b) {
                            handle_midi_msg(
                                node,
                                bt,
                                &mut panel,
                                &mut pending_bank_save,
                                &mut global_save_due_ms,
                                &mut ui_dirty,
                                &mut full_clear_next,
                                TICK_MS.load(Ordering::Relaxed),
                                MidiTransport::Usb,
                                msg,
                            );
                        }
                        continue;
                    }
                    if b == 0xF0 {
                        sysex_buf[0] = 0xF0;
                        sysex_len = 1;
                        in_sysex = true;
                    } else if in_sysex {
                        if sysex_len < sysex_buf.len() {
                            sysex_buf[sysex_len] = b;
                            sysex_len += 1;
                        } else {
                            in_sysex = false;
                            sysex_len = 0;
                        }
                        if b == 0xF7 && in_sysex {
                            in_sysex = false;
                            let frame = &sysex_buf[..sysex_len];
                            if opengp150_core::ext_host::owns_frame(frame) {
                                let prev = panel.ext_host.view();
                                panel.ext_host.receive(frame, TICK_MS.load(Ordering::Relaxed));
                                panel.ext_host_cursor = panel.ext_host.view().panel_row(panel.ext_host_cursor, 0);
                                ui_dirty |= panel.page == lpspi::UiPage::BlockParams && panel.ext_host.view() != prev;
                                sysex_len = 0;
                                continue;
                            }
                            let now_tick = TICK_MS.load(Ordering::Relaxed);
                            process_sysex_frame_on_link(
                                node,
                                rx,
                                bt,
                                &mut panel,
                                &sysex_buf[..sysex_len],
                                false,
                                &mut pending_bank_save,
                                &mut global_save_due_ms,
                                &mut ui_dirty,
                                &mut full_clear_next,
                                now_tick,
                            );
                            sysex_len = 0;
                        }
                    } else if let Some(msg) = usb_midi_parser.feed_byte(b) {
                        handle_midi_msg(
                            node,
                            bt,
                            &mut panel,
                            &mut pending_bank_save,
                            &mut global_save_due_ms,
                            &mut ui_dirty,
                            &mut full_clear_next,
                            TICK_MS.load(Ordering::Relaxed),
                            MidiTransport::Usb,
                            msg,
                        );
                    }
                }

                // 5) Poll LPUART1 6.35 mm TRS MIDI IN (31,250 baud 8N1 when EXP/FS jack is set to TRS MIDI).
                while let Some(b) = controls_uart::poll_uart1_midi_byte() {
                    did_work = true;
                    if node.global.ext_jack_mode != 2 {
                        continue;
                    }
                    if let Some(msg) = trs_midi_parser.feed_byte(b) {
                        handle_midi_msg(
                            node,
                            bt,
                            &mut panel,
                            &mut pending_bank_save,
                            &mut global_save_due_ms,
                            &mut ui_dirty,
                            &mut full_clear_next,
                            TICK_MS.load(Ordering::Relaxed),
                            MidiTransport::Trs,
                            msg,
                        );
                    }
                }

                // 6) Periodic 10 ms panel switch, encoder, LED, EXP1 pedal & LCD refresh.
                let now_ms = TICK_MS.load(Ordering::Relaxed);
                if now_ms.wrapping_sub(last_poll_ms) >= 10 {
                    did_work = true;
                    last_poll_ms = now_ms;
                    let prev_host = panel.ext_host.view();
                    let host_enabled = node.global.usb_mode == opengp150_core::USB_MODE_FX_LOOP && usb1::is_configured();
                    if let Some(request) = panel.ext_host.poll(now_ms, host_enabled) {
                        let _ = usb1::send_midi_sysex(request.as_bytes());
                    }
                    panel.ext_host_cursor = panel.ext_host.view().panel_row(panel.ext_host_cursor, 0);
                    ui_dirty |= panel.page == lpspi::UiPage::BlockParams && panel.ext_host.view() != prev_host;

                    // MASTER volume knob (`adc[0]`: ADC1 ch 12, stock `0x29e8d`) + EXP1 (`adc[1]`: ADC1 ch 10, stock `0x29e25`)
                    let adc = controls_uart::read_adc_etc_channels();
                    bat_smoothed = bat_trim.push(adc[6]);
                    let chg_pin_raw = controls_uart::read_charger_ic_active();
                    let _ = controls_uart::pmu_service_10ms(now_ms);
                    bt.tick_10ms(now_ms);
                    if clocks::take_clock_step_event() {
                        bat_tracker.notify_clock_step();
                    }
                    let dt_pmu = now_ms.wrapping_sub(last_pmu_poll_ms);
                    let need_pmu_seed = !bat_tracker.seeded && controls_uart::pmu_status_seen();
                    if need_pmu_seed || dt_pmu >= 250 {
                        let audio_blk = with_irq_off(|| node.dsp.blocks_processed);
                        let dt_step = bat_tracker.dt_ms_from_audio_blocks(audio_blk, dt_pmu.clamp(10, 1000));
                        last_pmu_poll_ms = now_ms;
                        let pmu_now = controls_uart::pmu_ext_diag();
                        let bat_mv = controls_uart::battery_mv_from_adc(bat_smoothed);
                        let next_bat_pct = bat_tracker.update(
                            bat_mv,
                            None,
                            controls_uart::pmu_status_seen(),
                            (pmu_now.flags & 0x01) != 0,
                            (pmu_now.flags & 0x08) != 0,
                            (pmu_now.flags & 0x10) != 0,
                            (pmu_now.flags & 0x04) != 0,
                            chg_pin_raw,
                            dt_step,
                            now_ms,
                        );
                        let bat_charging = bat_tracker.is_actively_charging();
                        let chg_state_u8 = bat_tracker.chg_state as u8;
                        let raw_soc = bat_tracker.raw_soc_pct;
                        let ocv_mv = bat_tracker.last_ocv_mv;
                        let filt_mv = bat_tracker.filt_mv_u16();
                        let chg_changed =
                            node.battery_pct != next_bat_pct || node.battery_charging != bat_charging;
                        if chg_changed
                            || node.bat_adc_raw != bat_smoothed
                            || node.pmu_chg_state != chg_state_u8
                            || node.pmu_ocv_mv != ocv_mv
                            || node.pmu_filt_mv != filt_mv
                        {
                            with_irq_off(|| {
                                node.battery_pct = next_bat_pct;
                                node.battery_charging = bat_charging;
                                node.bat_adc_raw = bat_smoothed;
                                node.bat_mv = bat_mv;
                                node.pmu_chg_state = chg_state_u8;
                                node.pmu_raw_soc = raw_soc;
                                node.pmu_ocv_mv = ocv_mv;
                                node.pmu_filt_mv = filt_mv;
                                node.pmu_chg_ma = opengp150_core::pmu::CHG_MA_UNAVAILABLE;
                            });
                            if chg_changed {
                                ui_dirty = true;
                            }
                        }
                    }
                    master_smoothed = (((master_smoothed as u32) * 3 + (adc[0] as u32)) / 4) as u16;
                    let cur_out_vol = node.global.output_vol;
                    if cur_out_vol != last_seen_output_vol {
                        // Digital P-VOL / Suite / Global change: yield control to the new value until the physical pot moves.
                        last_seen_output_vol = cur_out_vol;
                        master_moved = false;
                        last_master_raw = master_smoothed;
                    }
                    let pot_delta = master_smoothed.abs_diff(last_master_raw);
                    if pot_delta >= 48
                        || (master_moved
                            && pot_delta >= 6
                            && ((master_smoothed <= 16 && cur_out_vol != 0)
                                || (master_smoothed >= 4079 && cur_out_vol != 100)))
                    {
                        master_moved = true;
                        last_master_raw = master_smoothed;
                        let vol = (((master_smoothed as u32) * 100 + 2047) / 4095).min(100) as u8;
                        if cur_out_vol != vol {
                            with_irq_off(|| {
                                node.global.output_vol = vol;
                            });
                            OUT_TRIM_BITS.store(((vol as f32) / 80.0).to_bits(), Ordering::Relaxed);
                            last_seen_output_vol = vol;
                            global_save_due_ms = Some(now_ms.wrapping_add(800));
                            ui_dirty = true;
                        }
                    }

                    let exp_deadband = if panel.page == lpspi::UiPage::ExpMenu {
                        6
                    } else {
                        24
                    };
                    exp_smoothed = (((exp_smoothed as u32) * 3 + (adc[1] as u32)) / 4) as u16;
                    if node.exp1_raw.abs_diff(exp_smoothed) >= 2 {
                        with_irq_off(|| {
                            node.exp1_raw = exp_smoothed;
                        });
                    }
                    let in_exp_menu_staging = panel.page == lpspi::UiPage::ExpMenu
                        && (panel.param_editing || panel.exp_draft.dirty);
                    let exp_cfg = if panel.page == lpspi::UiPage::ExpMenu && panel.exp_cal_step == 0 {
                        panel.exp_draft.draft
                    } else {
                        with_irq_off(|| node.global)
                    };
                    let pct_now = compute_exp_pct(
                        exp_smoothed,
                        exp_cfg.exp_cal_min,
                        exp_cfg.exp_cal_max,
                    );
                    if !in_exp_menu_staging
                        && node.global.exp_source != 1
                        && toe_detector.poll(
                            exp_smoothed,
                            node.global.exp_cal_min,
                            node.global.exp_cal_max,
                            node.global.exp1_toe_cal_raw,
                            node.global.exp1_toe_thresh,
                            now_ms,
                        )
                    {
                        with_irq_off(|| {
                            let _ = node.toggle_exp1_ab();
                        });
                        ui_dirty = true;
                    }
                    let at_exp_end = (pct_now == 0 && panel.exp_pct != 0)
                        || (pct_now == 100 && panel.exp_pct != 100);
                    if exp_smoothed.abs_diff(last_exp_raw) > exp_deadband || at_exp_end {
                        last_exp_raw = exp_smoothed;
                        if pct_now != panel.exp_pct {
                            panel.exp_pct = pct_now;
                            if !in_exp_menu_staging && node.global.exp_source != 1 {
                                with_irq_off(|| node.apply_exp_pedal(0, pct_now));
                            }
                            ui_dirty = true;
                        } else if panel.page == lpspi::UiPage::ExpMenu {
                            ui_dirty = true;
                        }
                    }

                    exp2_smoothed = (((exp2_smoothed as u32) * 3 + (adc[2] as u32)) / 4) as u16;
                    let diag_exp2 = if node.global.ext_jack_mode == 1 {
                        exp2_smoothed
                    } else {
                        0xFFFF
                    };
                    if node.exp2_raw != diag_exp2
                        && (diag_exp2 == 0xFFFF
                            || node.exp2_raw == 0xFFFF
                            || node.exp2_raw.abs_diff(diag_exp2) >= 2)
                    {
                        with_irq_off(|| {
                            node.exp2_raw = diag_exp2;
                        });
                    }
                    if exp_cfg.ext_jack_mode == 1 {
                        let pct2_now = compute_exp_pct(
                            exp2_smoothed,
                            exp_cfg.exp2_cal_min,
                            exp_cfg.exp2_cal_max,
                        );
                        let at_exp2_end = (pct2_now == 0 && panel.exp2_pct != 0)
                            || (pct2_now == 100 && panel.exp2_pct != 100);
                        if exp2_smoothed.abs_diff(last_exp2_raw) > exp_deadband || at_exp2_end {
                            last_exp2_raw = exp2_smoothed;
                            if pct2_now != panel.exp2_pct {
                                panel.exp2_pct = pct2_now;
                                if !in_exp_menu_staging
                                    && node.global.ext_jack_mode == 1
                                    && node.global.exp_source != 0
                                {
                                    with_irq_off(|| node.apply_exp_pedal(2, pct2_now));
                                }
                                ui_dirty = true;
                            } else if panel.page == lpspi::UiPage::ExpMenu {
                                ui_dirty = true;
                            }
                        }
                    }

                    // 4 hardware quadrature encoders: [PARA, Knob 1, Knob 2, Knob 3]
                    let [d_para, d_k1, d_k2, d_k3] =
                        controls_uart::read_encoder_deltas(&mut enc_filters);
                    let d_para_menu = d_para.signum();
                    let external_page = panel.page == lpspi::UiPage::BlockParams && {
                        let slot = (panel.selected_block as usize).min(BLOCK_COUNT - 1);
                        with_irq_off(|| effect_category_from_id(node.dsp.slots[slot].effect_id, slot) == opengp150_core::CAT_USB_FX_LOOP)
                    };
                    if d_para != 0 {
                        if node.tuner.enabled {
                            panel.tuner_page ^= 1;
                            ui_dirty = true;
                        } else {
                        match panel.page {
                            lpspi::UiPage::Home | lpspi::UiPage::EditChain => {
                                let (next_blk, next_eid) = with_irq_off(|| {
                                    let nb = step_selected_in_order(&node.dsp.order, panel.selected_block, d_para_menu);
                                    (nb, node.dsp.slots[(nb as usize).min(BLOCK_COUNT - 1)].effect_id)
                                });
                                panel.selected_block = next_blk;
                                sync_panel_param_menu_eid(&mut panel, next_eid, false);
                            }
                            lpspi::UiPage::BlockParams if external_page => {
                                panel.ext_host_cursor = panel.ext_host.view().panel_row(panel.ext_host_cursor, d_para_menu as i8);
                            }
                            lpspi::UiPage::BlockParams => {
                                let sel = (panel.selected_block as usize).min(BLOCK_COUNT - 1);
                                let eid = with_irq_off(|| node.dsp.slots[sel].effect_id);
                                let descs = effect_param_descs(eid, sel);
                                let count = descs.len();
                                let is_rotary_edit = opengp150_core::is_rotary_block_edit(
                                    with_irq_off(|| node.global.startup_view),
                                    eid,
                                    sel,
                                );
                                if is_rotary_edit {
                                    // Simplified rotary BLOCK EDIT: PARA turn switches Model/Slot in-place
                                    // without jumping pages; single-model blocks page through params.
                                    let cur_page = (panel.param_cursor as usize) / 3;
                                    if let Some(model_row_idx) =
                                        opengp150_core::block_para_model_desc_index(eid, sel)
                                    {
                                        let cur_p_idx = descs
                                            .get(model_row_idx)
                                            .map(|d| d.param_idx as usize)
                                            .unwrap_or(usize::MAX);
                                        let prev_ir_pref = with_irq_off(|| node.global.ir_taps_pref);
                                        let needs_muted =
                                            param_needs_muted_switch(eid, sel, cur_p_idx);
                                        if needs_muted {
                                            begin_preset_switch(node);
                                        }
                                        let mut apply_model = || {
                                            adjust_block_param(
                                                node,
                                                sel,
                                                model_row_idx,
                                                d_para_menu,
                                            );
                                            node.save_active_to_bank_if_auto();
                                            (node.dsp.slots[sel].effect_id, node.global.ir_taps_pref)
                                        };
                                        let (new_eid, new_ir_pref) = if needs_muted {
                                            let e = apply_model();
                                            finish_switch_fade_in(node);
                                            e
                                        } else {
                                            with_irq_off(apply_model)
                                        };
                                        panel.param_editing = false;
                                        let new_count = effect_param_descs(new_eid, sel).len();
                                        let max_page = new_count.saturating_sub(1) / 3;
                                        panel.param_cursor = (cur_page.min(max_page) * 3)
                                            .min(new_count.saturating_sub(1)) as u8;
                                        panel.param_scroll = 0;
                                        pending_bank_save =
                                            Some((node.active_slot, now_ms.wrapping_add(600)));
                                        if new_ir_pref != prev_ir_pref {
                                            global_save_due_ms = Some(now_ms.wrapping_add(800));
                                        }
                                    } else if count > 0 {
                                        let total_pages = count.div_ceil(3).max(1);
                                        let next_page = (cur_page as i32 + d_para_menu as i32)
                                            .rem_euclid(total_pages as i32) as usize;
                                        panel.param_cursor =
                                            (next_page * 3).min(count.saturating_sub(1)) as u8;
                                        panel.param_editing = false;
                                    }
                                } else if panel.param_editing {
                                    let was_model = descs
                                        .get(panel.param_cursor as usize)
                                        .is_some_and(|d| d.unit == opengp150_core::ParamUnit::ModelIndex);
                                    let cur_p_idx = descs
                                        .get(panel.param_cursor as usize)
                                        .map(|d| d.param_idx as usize)
                                        .unwrap_or(usize::MAX);
                                    let prev_ir_pref = with_irq_off(|| node.global.ir_taps_pref);
                                    let needs_muted = param_needs_muted_switch(
                                        eid,
                                        sel,
                                        cur_p_idx,
                                    );
                                    if needs_muted {
                                        begin_preset_switch(node);
                                    }
                                    let mut apply_para = || {
                                        adjust_block_param(
                                            node,
                                            sel,
                                            panel.param_cursor as usize,
                                            d_para,
                                        );
                                        node.save_active_to_bank_if_auto();
                                        (node.dsp.slots[sel].effect_id, node.global.ir_taps_pref)
                                    };
                                    let (new_eid, new_ir_pref) = if needs_muted {
                                        let e = apply_para();
                                        finish_switch_fade_in(node);
                                        e
                                    } else {
                                        with_irq_off(apply_para)
                                    };
                                    sync_panel_param_menu_eid(&mut panel, new_eid, was_model);
                                    pending_bank_save = Some((node.active_slot, now_ms.wrapping_add(600)));
                                    if new_ir_pref != prev_ir_pref {
                                        global_save_due_ms = Some(now_ms.wrapping_add(800));
                                    }
                                } else if count > 0 {
                                    let (sel_cat, ir_val, nam_pwr_val) = with_irq_off(|| {
                                        (
                                            effect_category_from_id(eid, sel),
                                            node.dsp.slots[sel].params[opengp150_core::CAB_IR_SLOT_PARAM_IDX],
                                            node.dsp.slots[sel].params[opengp150_core::NAM_PWR_AMP_PARAM_IDX],
                                        )
                                    });
                                    let step_dir: i16 = if d_para_menu >= 0 { 1 } else { -1 };
                                    let mut next_cur = ((panel.param_cursor as i16 + d_para_menu as i16)
                                        .rem_euclid(count as i16))
                                        as usize;
                                    // Skip greyed-out built-in cab parameters or disabled NAM Power Amp EQ when inactive.
                                    for _ in 0..count {
                                        let d = descs[next_cur];
                                        if !opengp150_core::is_cab_param_disabled_for_ir(
                                            sel_cat,
                                            d.param_idx,
                                            ir_val,
                                        ) && !opengp150_core::is_nam_power_param_disabled(
                                            sel_cat,
                                            d.param_idx,
                                            nam_pwr_val,
                                        ) {
                                            break;
                                        }
                                        next_cur = ((next_cur as i16 + step_dir)
                                            .rem_euclid(count as i16))
                                            as usize;
                                    }
                                    panel.param_cursor = next_cur as u8;
                                    sync_panel_param_menu_eid(&mut panel, eid, false);
                                }
                            }
                            lpspi::UiPage::GlobalMenu => {
                                match panel.global_subpage {
                                    None => {
                                        panel.factory_reset_arm = false;
                                        panel.global_cursor =
                                            ((panel.global_cursor as i16 + d_para_menu as i16)
                                                .rem_euclid(lpspi::GLOBAL_CATEGORY_COUNT as i16))
                                                as u8;
                                    }
                                    Some(cat) => {
                                        let items = lpspi::global_category_items(cat);
                                        if panel.param_editing {
                                            let cur_item = lpspi::global_subpage_item_idx(cat, panel.global_cursor);
                                            let (changed, should_persist) = apply_global_panel_step(
                                                node, &mut panel, bt, cur_item, d_para,
                                            );
                                            if changed && should_persist {
                                                global_save_due_ms = Some(now_ms.wrapping_add(800));
                                            }
                                        } else {
                                            panel.factory_reset_arm = false;
                                            panel.global_cursor =
                                                ((panel.global_cursor as i16 + d_para_menu as i16)
                                                    .rem_euclid(items.len() as i16))
                                                    as u8;
                                        }
                                    }
                                }
                            }
                            lpspi::UiPage::GlobalEqMenu => {
                                if panel.param_editing {
                                    let cur_item = panel.global_eq_cursor as usize;
                                    if with_irq_off(|| adjust_global_eq_item(node, cur_item, d_para)) {
                                        global_save_due_ms = Some(now_ms.wrapping_add(800));
                                    }
                                } else {
                                    panel.global_eq_cursor = ((panel.global_eq_cursor as i16
                                        + d_para_menu as i16)
                                        .rem_euclid(lpspi::GLOBAL_EQ_MENU_ITEMS as i16))
                                        as u8;
                                }
                            }
                            lpspi::UiPage::QuickKnobMenu => {
                                if panel.param_editing {
                                    step_quick_knob_menu_row(
                                        node,
                                        panel.global_eq_cursor as usize,
                                        d_para,
                                        now_ms,
                                        &mut global_save_due_ms,
                                    );
                                } else {
                                    panel.global_eq_cursor = ((panel.global_eq_cursor as i16
                                        + d_para_menu as i16)
                                        .rem_euclid(lpspi::QUICK_KNOB_MENU_ITEMS as i16))
                                        as u8;
                                }
                            }
                            lpspi::UiPage::ExpMenu => {
                                if panel.exp_cal_step == 0 {
                                    if panel.param_editing {
                                        let cur_item = panel.exp_cursor as usize;
                                        let _ = stage_exp_panel_step(
                                            &mut panel,
                                            cur_item,
                                            d_para,
                                            exp_smoothed,
                                            exp2_smoothed,
                                        );
                                    } else {
                                        panel.exp_cursor = ((panel.exp_cursor as i16 + d_para_menu as i16)
                                            .rem_euclid(lpspi::EXP_MENU_ITEMS as i16))
                                            as u8;
                                    }
                                }
                            }
                            lpspi::UiPage::SetlistDeck => {
                                if d_para != 0 {
                                    let switched = with_irq_off(|| node.step_setlist_song(d_para as i32));
                                    if switched {
                                        let sel = (panel.selected_block as usize).min(BLOCK_COUNT - 1);
                                        let eid = with_irq_off(|| node.dsp.slots[sel].effect_id);
                                        sync_panel_param_menu_eid(&mut panel, eid, false);
                                    }
                                }
                            }
                            lpspi::UiPage::AutoTrimWizard => {
                                panel.auto_trim_until_ms = now_ms.wrapping_add(5000);
                                panel.auto_trim_peak = 0.0;
                                panel.auto_trim_live_peak = 0.0;
                                with_irq_off(|| {
                                    node.dsp.raw_adc_peak_hold_ui = 0.0;
                                });
                            }
                            lpspi::UiPage::SavePrompt => {
                                let cur = (panel.save_cursor as usize).min(15);
                                panel.save_name[cur] = step_save_char(panel.save_name[cur], d_para);
                            }
                            lpspi::UiPage::Looper => {}
                            lpspi::UiPage::DrumMenu => {
                                if panel.param_editing {
                                    let packed = with_irq_off(|| {
                                        match panel.drum_cursor {
                                            0 => {
                                                node.drum.enabled = !node.drum.enabled;
                                                if node.drum.enabled && node.drum.sync {
                                                    node.dsp.tempo_bpm = node.drum.bpm.clamp(40, 250);
                                                }
                                            }
                                            1 => {
                                                node.drum.style =
                                                    ((node.drum.style as i16 + d_para_menu as i16)
                                                        .rem_euclid(opengp150_core::drums::DRUM_STYLE_COUNT as i16))
                                                        as u8;
                                            }
                                            2 => {
                                                let next_bpm = (node.drum.bpm as i32 + d_para as i32)
                                                    .clamp(40, 250)
                                                    as u16;
                                                node.set_drum_bpm(next_bpm);
                                            }
                                            3 => {
                                                node.drum.subdivision =
                                                    ((node.drum.subdivision as i16 + d_para_menu as i16)
                                                        .rem_euclid(opengp150_core::drums::DRUM_SUBDIV_COUNT as i16))
                                                        as u8;
                                            }
                                            4 => {
                                                node.drum.volume = (node.drum.volume as i32 + d_para as i32)
                                                    .clamp(0, 100)
                                                    as u8;
                                            }
                                            _ => {
                                                node.set_drum_sync(!node.drum.sync);
                                            }
                                        }
                                        node.drum.pack_u32()
                                    });
                                    DRUM_STATE_PACKED.store(packed, Ordering::Release);
                                } else {
                                    panel.drum_cursor = ((panel.drum_cursor as i16
                                        + d_para_menu as i16)
                                        .rem_euclid(lpspi::DRUM_MENU_ITEMS as i16))
                                        as u8;
                                }
                            }
                            lpspi::UiPage::HelpGuide => {
                                let d = if d_para >= 0 { 1i16 } else { -1i16 };
                                panel.help_page = ((panel.help_page as i16 + d)
                                    .rem_euclid(lpspi::HELP_GUIDE_PAGES as i16))
                                    as u8;
                                full_clear_next = true;
                            }
                            lpspi::UiPage::StompGig | lpspi::UiPage::CustomMain => {
                                // Dedicated PARA turn on FSSD / Custom: browse presets directly — NEVER touch selected_block!
                                flush_pending_bank_save(node, &mut pending_bank_save);
                                step_preset_glitch_free(node, d_para_menu);
                                emit_pc_feedback_if_enabled(node, bt);
                                global_save_due_ms = Some(now_ms.wrapping_add(500));
                            }
                        }
                        ui_dirty = true;
                        }
                    }

                    let knob_deltas = [d_k1, d_k2, d_k3];
                    if knob_deltas != [0, 0, 0] {
                        if node.tuner.enabled {
                            if (panel.tuner_page & 1) == 0 {
                                with_irq_off(|| {
                                    if d_k1 != 0 {
                                        node.tuner.input_src = if node.tuner.input_src == 0 { 1 } else { 0 };
                                    }
                                    if d_k2 != 0 {
                                        node.tuner.a4_hz = (node.tuner.a4_hz as i32 + d_k2.signum() as i32)
                                            .clamp(430, 450) as u16;
                                    }
                                    if d_k3 != 0 {
                                        node.tuner.offset_cents = (node.tuner.offset_cents as i32 + d_k3 as i32)
                                            .clamp(-50, 50) as i8;
                                    }
                                });
                            } else {
                                let mut save_trim = false;
                                with_irq_off(|| {
                                    if d_k1 != 0 {
                                        node.tuner.mode = ((node.tuner.mode as i16 + d_k1.signum() as i16)
                                            .rem_euclid(3)) as u8;
                                    }
                                    if d_k2 != 0 {
                                        node.tuner.flat_semitones = (node.tuner.flat_semitones as i16
                                            + d_k2.signum() as i16)
                                            .clamp(0, 4) as u8;
                                    }
                                    if d_k3 != 0 {
                                        node.global.input_level_db = (node.global.input_level_db as i32
                                            + d_k3 as i32)
                                            .clamp(-20, 20) as i8;
                                        save_trim = true;
                                    }
                                });
                                if save_trim {
                                    global_save_due_ms = Some(now_ms.wrapping_add(800));
                                }
                            }
                            ui_dirty = true;
                        } else {
                        match panel.page {
                            lpspi::UiPage::Home => {
                                let targets = with_irq_off(|| node.global.home_quick_knobs);
                                step_custom_quick_knobs(
                                    node,
                                    &mut panel,
                                    targets,
                                    knob_deltas,
                                    now_ms,
                                    &mut pending_bank_save,
                                    &mut global_save_due_ms,
                                );
                            }
                            lpspi::UiPage::BlockParams if external_page => {
                                if d_k1 != 0 {
                                    if panel.ext_host_cursor == 0 {
                                        panel.ext_host.browse(i32::from(d_k1));
                                    } else {
                                        panel.ext_host.tweak(usize::from(panel.ext_host_cursor - 1), i32::from(d_k1));
                                    }
                                }
                                if d_k2 != 0 || d_k3 != 0 {
                                    let sel = (panel.selected_block as usize).min(BLOCK_COUNT - 1);
                                    with_irq_off(|| {
                                        let step = if node.global.fine_param_step { 0.1f32 } else { 0.5f32 };
                                        if d_k2 != 0 {
                                            let cur = node.dsp.slots[sel].params[opengp150_core::USB_FX_SEND_PARAM_IDX];
                                            let base = if cur.is_finite() { cur } else { 0.0 };
                                            node.dsp.slots[sel].params[opengp150_core::USB_FX_SEND_PARAM_IDX] =
                                                (base + d_k2 as f32 * step).clamp(
                                                    opengp150_core::USB_FX_LEVEL_MIN_DB,
                                                    opengp150_core::USB_FX_LEVEL_MAX_DB,
                                                );
                                        }
                                        if d_k3 != 0 {
                                            let cur = node.dsp.slots[sel].params[opengp150_core::USB_FX_RETURN_PARAM_IDX];
                                            let base = if cur.is_finite() { cur } else { 0.0 };
                                            node.dsp.slots[sel].params[opengp150_core::USB_FX_RETURN_PARAM_IDX] =
                                                (base + d_k3 as f32 * step).clamp(
                                                    opengp150_core::USB_FX_LEVEL_MIN_DB,
                                                    opengp150_core::USB_FX_LEVEL_MAX_DB,
                                                );
                                        }
                                        node.save_active_to_bank_if_auto();
                                    });
                                    pending_bank_save = Some((node.active_slot, now_ms.wrapping_add(600)));
                                }
                            }
                            lpspi::UiPage::BlockParams => {
                                let sel = (panel.selected_block as usize).min(BLOCK_COUNT - 1);
                                let eid = with_irq_off(|| node.dsp.slots[sel].effect_id);
                                let descs = effect_param_descs(eid, sel);
                                let sel_cat = opengp150_core::effect_category_from_id(eid, sel);
                                let sel_m = opengp150_core::effect_model_from_id(eid, sel);
                                let is_3row = (sel_cat == opengp150_core::CAT_EQ
                                    && matches!(
                                        opengp150_core::EqModel::from_usize(sel_m),
                                        opengp150_core::EqModel::Para5Band
                                            | opengp150_core::EqModel::Gtr7Band
                                            | opengp150_core::EqModel::Bass7Band
                                    ))
                                    || (sel_cat == 6
                                        && with_irq_off(|| {
                                            node.dsp.slots[sel].params[opengp150_core::CAB_IR_SLOT_PARAM_IDX]
                                        }) < 0.5);
                                let is_rotary_edit = opengp150_core::is_rotary_block_edit(
                                    with_irq_off(|| node.global.startup_view),
                                    eid,
                                    sel,
                                );
                                let scroll = if is_rotary_edit {
                                    ((panel.param_cursor as usize) / 3) * 3
                                } else if is_3row {
                                    (panel.param_cursor as usize)
                                        .saturating_sub(2)
                                        .min(descs.len().saturating_sub(3))
                                } else {
                                    (panel.param_scroll as usize).min(descs.len().saturating_sub(5))
                                };
                                let mut was_model = false;
                                for (k, &dk) in knob_deltas.iter().enumerate() {
                                    if dk != 0
                                        && descs.get(scroll + k).is_some_and(|d| {
                                            d.unit == opengp150_core::ParamUnit::ModelIndex
                                        })
                                    {
                                        was_model = true;
                                    }
                                }
                                let prev_ir_pref = with_irq_off(|| node.global.ir_taps_pref);
                                let needs_muted = knob_deltas.iter().enumerate().any(|(k, &dk)| {
                                    dk != 0
                                        && param_needs_muted_switch(
                                            eid,
                                            sel,
                                            descs
                                                .get(scroll + k)
                                                .map(|d| d.param_idx as usize)
                                                .unwrap_or(usize::MAX),
                                        )
                                });
                                if needs_muted {
                                    begin_preset_switch(node);
                                }
                                let mut apply_knobs = || {
                                    for (k, &dk) in knob_deltas.iter().enumerate() {
                                        if dk != 0 {
                                            if is_rotary_edit && scroll + k < descs.len() {
                                                panel.param_cursor = (scroll + k) as u8;
                                            }
                                            adjust_block_param(node, sel, scroll + k, dk);
                                        }
                                    }
                                    node.save_active_to_bank_if_auto();
                                    (node.dsp.slots[sel].effect_id, node.global.ir_taps_pref)
                                };
                                let (new_eid, new_ir_pref) = if needs_muted {
                                    let e = apply_knobs();
                                    finish_switch_fade_in(node);
                                    e
                                } else {
                                    with_irq_off(apply_knobs)
                                };
                                sync_panel_param_menu_eid(&mut panel, new_eid, was_model);
                                pending_bank_save = Some((node.active_slot, now_ms.wrapping_add(600)));
                                if new_ir_pref != prev_ir_pref {
                                    global_save_due_ms = Some(now_ms.wrapping_add(800));
                                }
                            }
                            lpspi::UiPage::EditChain => {
                                let sel = (panel.selected_block as usize).min(BLOCK_COUNT - 1);
                                let new_eid = with_irq_off(|| {
                                    if d_k1 != 0 {
                                        move_slot_in_order(node, sel, d_k1);
                                    }
                                    if d_k2 != 0 {
                                        let cur_state = if opengp150_core::is_effect_empty(
                                            node.dsp.slots[sel].effect_id,
                                        ) {
                                            opengp150_core::CATEGORY_COUNT as i16
                                        } else {
                                            effect_category_from_id(
                                                node.dsp.slots[sel].effect_id,
                                                sel,
                                            ) as i16
                                        };
                                        let categories = (opengp150_core::CATEGORY_COUNT + 1) as i16;
                                        let mut next_state = (cur_state + d_k2 as i16).rem_euclid(categories) as usize;
                                        if next_state == opengp150_core::CAT_USB_FX_LOOP
                                            && !node.can_set_slot_effect(sel, default_effect_id_for_category(next_state))
                                        {
                                            next_state = (next_state as i16 + (d_k2 as i16).signum()).rem_euclid(categories) as usize;
                                        }
                                        if next_state >= opengp150_core::CATEGORY_COUNT {
                                            node.set_slot_effect_id(
                                                sel,
                                                opengp150_core::EFFECT_ID_EMPTY,
                                            );
                                        } else {
                                            node.set_slot_effect_id(
                                                sel,
                                                default_effect_id_for_category(next_state),
                                            );
                                            if !node.dsp.slots[sel].enabled {
                                                node.toggle_slot_power(sel);
                                            }
                                        }
                                    }
                                    if d_k3 != 0
                                        && effect_category_from_id(node.dsp.slots[sel].effect_id, sel) != opengp150_core::CAT_USB_FX_LOOP
                                    {
                                        let cur_r = node.dsp.routes[sel].min(2) as i16;
                                        let next_r = (cur_r + d_k3 as i16).rem_euclid(3) as u8;
                                        node.set_slot_route(sel, next_r);
                                    }
                                    node.save_active_to_bank_if_auto();
                                    node.dsp.slots[sel].effect_id
                                });
                                if d_k2 != 0 {
                                    sync_panel_param_menu_eid(&mut panel, new_eid, false);
                                }
                                pending_bank_save = Some((node.active_slot, now_ms.wrapping_add(600)));
                            }
                            lpspi::UiPage::GlobalMenu => {
                                if let Some(cat) = panel.global_subpage {
                                    let items = lpspi::global_category_items(cat);
                                    let cur = (panel.global_cursor as usize).min(items.len().saturating_sub(1));
                                    let scroll = lpspi::global_subpage_item_scroll(cat, cur);
                                    for (k, &dk) in knob_deltas.iter().enumerate() {
                                        if dk != 0 {
                                            if let Some(&item_idx_u8) = items.get(scroll + k) {
                                                let (changed, should_persist) = apply_global_panel_step(
                                                    node, &mut panel, bt, item_idx_u8 as usize, dk,
                                                );
                                                if changed && should_persist {
                                                    global_save_due_ms = Some(now_ms.wrapping_add(800));
                                                }
                                            }
                                        }
                                    }
                                }
                            }
                            lpspi::UiPage::GlobalEqMenu => {
                                let cur = (panel.global_eq_cursor as usize)
                                    .min(lpspi::GLOBAL_EQ_MENU_ITEMS - 1);
                                let scroll = cur.saturating_sub(3);
                                for (k, &dk) in knob_deltas.iter().enumerate() {
                                    let item_idx = scroll + k;
                                    if dk != 0
                                        && with_irq_off(|| adjust_global_eq_item(node, item_idx, dk))
                                    {
                                        global_save_due_ms = Some(now_ms.wrapping_add(800));
                                    }
                                }
                            }
                            lpspi::UiPage::QuickKnobMenu => {
                                let cur = (panel.global_eq_cursor as usize)
                                    .min(lpspi::QUICK_KNOB_MENU_ITEMS - 1);
                                let scroll = cur.saturating_sub(4);
                                for (k, &dk) in knob_deltas.iter().enumerate() {
                                    if dk != 0 {
                                        step_quick_knob_menu_row(
                                            node,
                                            scroll + k,
                                            dk,
                                            now_ms,
                                            &mut global_save_due_ms,
                                        );
                                    }
                                }
                            }
                            lpspi::UiPage::ExpMenu => {
                                if panel.exp_cal_step == 0 {
                                    let cur = (panel.exp_cursor as usize)
                                        .min(lpspi::EXP_MENU_ITEMS - 1);
                                    let scroll = cur.saturating_sub(4);
                                    for (k, &dk) in knob_deltas.iter().enumerate() {
                                        let item_idx = scroll + k;
                                        if dk != 0 {
                                            let _ = stage_exp_panel_step(
                                                &mut panel,
                                                item_idx,
                                                dk,
                                                exp_smoothed,
                                                exp2_smoothed,
                                            );
                                        }
                                    }
                                }
                            }
                            lpspi::UiPage::SetlistDeck => {}
                            lpspi::UiPage::AutoTrimWizard => {
                                if d_k3 != 0 {
                                    with_irq_off(|| {
                                        node.global.input_level_db = (node.global.input_level_db as i32
                                            + d_k3 as i32)
                                            .clamp(-20, 20) as i8;
                                    });
                                    global_save_due_ms = Some(now_ms.wrapping_add(800));
                                }
                            }
                            lpspi::UiPage::SavePrompt => {
                                if d_k1 != 0 {
                                    panel.save_cursor = ((panel.save_cursor as i16 + d_k1 as i16)
                                        .rem_euclid(16))
                                        as u8;
                                }
                                if d_k2 != 0 {
                                    let cur = opengp150_core::normalize_preset_slot(node.active_slot) as i16
                                        - opengp150_core::PRESET_SLOT_MIN as i16;
                                    node.active_slot = ((cur + d_k2 as i16)
                                        .rem_euclid(opengp150_core::PRESET_SLOT_COUNT as i16)
                                        + opengp150_core::PRESET_SLOT_MIN as i16)
                                        as u16;
                                }
                                if d_k3 != 0 {
                                    let cur = (panel.save_cursor as usize).min(15);
                                    panel.save_name[cur] =
                                        step_save_char(panel.save_name[cur], d_k3);
                                }
                            }
                            lpspi::UiPage::Looper => {
                                with_irq_off(|| {
                                    if d_k1 != 0 {
                                        node.looper.post_fx = !node.looper.post_fx;
                                    }
                                    if d_k2 != 0 {
                                        node.looper.level_pct =
                                            (node.looper.level_pct as i32 + d_k2 as i32).clamp(0, 100) as u8;
                                    }
                                    if d_k3 != 0 {
                                        node.looper.feedback_pct =
                                            (node.looper.feedback_pct as i32 + d_k3 as i32).clamp(0, 100) as u8;
                                    }
                                });
                            }
                            lpspi::UiPage::DrumMenu => {
                                let packed = with_irq_off(|| {
                                    if d_k1 != 0 {
                                        node.drum.style =
                                            ((node.drum.style as i16 + d_k1.signum() as i16)
                                                .rem_euclid(opengp150_core::drums::DRUM_STYLE_COUNT as i16))
                                                as u8;
                                    }
                                    if d_k2 != 0 {
                                        let next_bpm =
                                            (node.drum.bpm as i32 + d_k2 as i32).clamp(40, 250) as u16;
                                        node.set_drum_bpm(next_bpm);
                                    }
                                    if d_k3 != 0 {
                                        node.drum.volume =
                                            (node.drum.volume as i32 + d_k3 as i32).clamp(0, 100) as u8;
                                    }
                                    node.drum.pack_u32()
                                });
                                DRUM_STATE_PACKED.store(packed, Ordering::Release);
                            }
                            lpspi::UiPage::HelpGuide => {
                                if d_k1 != 0 {
                                    let d = if d_k1 >= 0 { 1i16 } else { -1i16 };
                                    panel.help_page = ((panel.help_page as i16 + d)
                                        .rem_euclid(lpspi::HELP_GUIDE_PAGES as i16))
                                        as u8;
                                    full_clear_next = true;
                                }
                            }
                            lpspi::UiPage::CustomMain => {
                                let targets = with_irq_off(|| node.custom_lcd.knob_targets);
                                step_custom_quick_knobs(
                                    node,
                                    &mut panel,
                                    targets,
                                    knob_deltas,
                                    now_ms,
                                    &mut pending_bank_save,
                                    &mut global_save_due_ms,
                                );
                            }
                            lpspi::UiPage::StompGig => {
                                let targets = with_irq_off(|| {
                                    if node.global.startup_view == opengp150_core::STARTUP_VIEW_CUSTOM
                                        && node.custom_lcd_screen(2).screen_enabled()
                                    {
                                        node.custom_lcd_screen(2).knob_targets
                                    } else {
                                        node.global.fssd_quick_knobs
                                    }
                                });
                                step_custom_quick_knobs(
                                    node,
                                    &mut panel,
                                    targets,
                                    knob_deltas,
                                    now_ms,
                                    &mut pending_bank_save,
                                    &mut global_save_due_ms,
                                );
                            }
                        }
                        ui_dirty = true;
                        }
                    }

                    // Shift-register LEDs (`74HC595` active-low) & switch scan (`74HC165` + discrete GPIOs).
                    // Note: Bluetooth blue LED is `GPIO2[15]` (`set_panel_led`), not shift-register bit 6.
                    let bpm_now = node.dsp.tempo_bpm.clamp(40, 300) as u32;
                    let beat_period = (60_000 / bpm_now).max(150);
                    let tap_blink = fs_ctrl.tap_tempo_active && (now_ms % beat_period) < (beat_period / 3);
                    if panel.tap_tempo_active != fs_ctrl.tap_tempo_active || panel.tap_blink_on != tap_blink {
                        panel.tap_tempo_active = fs_ctrl.tap_tempo_active;
                        panel.tap_blink_on = tap_blink;
                        ui_dirty = true;
                    }
                    if panel.mode_toast_until_ms != 0
                        && now_ms.wrapping_sub(panel.mode_toast_until_ms) < 0x8000_0000
                        && (panel.mode_toast_code >= 10 || !fs_ctrl.mode_toast_active(now_ms))
                    {
                        panel.mode_toast_until_ms = 0;
                        ui_dirty = true;
                    }
                    let scene_color_bits = |cid: u8, scene_idx: u8| -> (u8, u8) {
                        let eff = if cid == 0 {
                            match scene_idx {
                                0 => 2,
                                1 => 3,
                                2 => 5,
                                _ => 6,
                            }
                        } else {
                            cid.min(7)
                        };
                        (
                            controls_uart::encode_fs_led_bits(0, eff),
                            controls_uart::encode_fs_led_bits(1, eff),
                        )
                    };
                    let cur_scene_idx = node.active_scenes.active_scene.min(3);
                    if cur_scene_idx != last_scene_seen {
                        last_scene_seen = cur_scene_idx;
                        scene_led_flash_until_ms = now_ms.wrapping_add(450);
                        ui_dirty = true;
                    }
                    let (sc_a_bits, sc_b_bits) =
                        scene_color_bits(node.global.scene_led_colors[cur_scene_idx as usize], cur_scene_idx);
                    let mut led_mask: u8 = if node.tuner.enabled {
                        if node.tuner.mode == 2 {
                            controls_uart::LED_FS_A_R | controls_uart::LED_FS_B_R
                        } else {
                            controls_uart::LED_FS_A_G | controls_uart::LED_FS_B_R
                        }
                    } else if panel.page == lpspi::UiPage::Looper {
                        use opengp150_core::looper::LooperState;
                        match node.looper.state {
                            LooperState::Recording => controls_uart::LED_FS_A_R,
                            LooperState::Overdubbing => controls_uart::LED_FS_A_R | controls_uart::LED_FS_A_G,
                            LooperState::Playing => controls_uart::LED_FS_A_G,
                            LooperState::Stopped => controls_uart::LED_FS_B_B,
                            LooperState::Empty => 0,
                        }
                    } else if panel.page == lpspi::UiPage::DrumMenu {
                        let fs_a = if node.drum.enabled {
                            controls_uart::LED_FS_A_G
                        } else {
                            0
                        };
                        fs_a | controls_uart::LED_FS_B_B
                    } else if node.global.footswitch_mode == 1 {
                        let mask = node.stomp_active_mask();
                        let stomp_led = |idx: usize, is_b: bool| -> u8 {
                            let s = &node.midi_cfg.stomps[idx];
                            if !s.enabled || ((mask >> idx) & 1) == 0 {
                                return 0;
                            }
                            let eff = if s.led_color == 0 { 2 } else { s.led_color.min(7) };
                            controls_uart::encode_fs_led_bits(u8::from(is_b), eff)
                        };
                        let mut m = stomp_led(0, false) | stomp_led(1, true);
                        if scene_led_flash_until_ms != 0
                            && scene_led_flash_until_ms.wrapping_sub(now_ms) < 0x8000_0000
                        {
                            m = sc_a_bits | sc_b_bits;
                        } else {
                            scene_led_flash_until_ms = 0;
                        }
                        if node.drum.enabled {
                            m |= controls_uart::LED_FS_B_B;
                        }
                        m
                    } else if node.global.footswitch_mode == 2 {
                        sc_a_bits | sc_b_bits
                    } else if node.global.footswitch_mode == 3 {
                        controls_uart::LED_FS_A_G | sc_b_bits
                    } else {
                        let fs_b = if node.drum.enabled {
                            sc_b_bits | controls_uart::LED_FS_B_B
                        } else {
                            sc_b_bits
                        };
                        sc_a_bits | fs_b
                    };

                    if fs_ctrl.tap_tempo_active {
                        led_mask &= !(controls_uart::LED_FS_A_R | controls_uart::LED_FS_A_G);
                        if tap_blink {
                            led_mask |= controls_uart::LED_FS_A_R | controls_uart::LED_FS_A_G;
                        }
                    }
                    if fs_b_flash_until_ms != 0 && fs_b_flash_until_ms.wrapping_sub(now_ms) < 0x8000_0000 {
                        led_mask |= controls_uart::LED_FS_B_B;
                    } else {
                        fs_b_flash_until_ms = 0;
                    }

                    let mut sr_in = [0u8; 1];
                    controls_uart::shift_reg_exchange(&[!led_mask], &mut sr_in);
                    let disc = controls_uart::read_discrete_switches();
                    let raw_sw = ((disc as u16) << 8) | (((!sr_in[0]) & 0x3F) as u16);

                    if raw_sw == prev_sw {
                        let rising = raw_sw & !stable_sw;
                        let falling = !raw_sw & stable_sw;
                        stable_sw = raw_sw;

                        if (falling & controls_uart::SW_EDIT) != 0 {
                            if edit_press_ms.take().is_some()
                                && !edit_hold_triggered
                                && matches!(
                                    panel.page,
                                    lpspi::UiPage::Home | lpspi::UiPage::BlockParams
                                )
                            {
                                let sel = (panel.selected_block as usize).min(BLOCK_COUNT - 1);
                                let sel_eid = with_irq_off(|| node.dsp.slots[sel].effect_id);
                                if slot_is_heavy_asset_cat(sel_eid, sel) {
                                    begin_preset_switch(node);
                                    node.toggle_slot_power(sel);
                                    node.save_active_to_bank_if_auto();
                                    finish_switch_fade_in(node);
                                } else {
                                    with_irq_off(|| {
                                        node.toggle_slot_power(sel);
                                        node.save_active_to_bank_if_auto();
                                    });
                                }
                                pending_bank_save = Some((node.active_slot, now_ms.wrapping_add(600)));
                                ui_dirty = true;
                            }
                            edit_hold_triggered = false;
                        }
                        if (falling & controls_uart::SW_DRUM) != 0 {
                            if drum_press_ms.take().is_some() && !drum_hold_triggered {
                                let packed = with_irq_off(|| {
                                    node.drum.enabled = !node.drum.enabled;
                                    if node.drum.enabled && node.drum.sync {
                                        node.dsp.tempo_bpm = node.drum.bpm.clamp(40, 250);
                                    }
                                    node.drum.pack_u32()
                                });
                                DRUM_STATE_PACKED.store(packed, Ordering::Release);
                                ui_dirty = true;
                            }
                            drum_hold_triggered = false;
                        }
                        if rising != 0 {
                            if (rising & (controls_uart::SW_FS_A | controls_uart::SW_FS_B)) != 0
                                && panel.page == lpspi::UiPage::SavePrompt
                            {
                                with_irq_off(|| {
                                    node.active_slot = panel.save_orig_slot;
                                });
                                panel.page = panel.save_prev_page;
                                panel.param_editing = false;
                                full_clear_next = true;
                            }

                            if node.global.ext_jack_mode == 0
                                && (rising & (controls_uart::SW_EXT_FS1 | controls_uart::SW_EXT_FS2)) != 0
                            {
                                let ext_stomp_slot = if (rising & controls_uart::SW_EXT_FS1) != 0 {
                                    Some(2usize)
                                } else {
                                    Some(3usize)
                                };
                                let use_stomp = ext_stomp_slot.is_some_and(|idx| {
                                    node.global.footswitch_mode == 1
                                        && with_irq_off(|| node.midi_cfg.stomps[idx].enabled)
                                });
                                if use_stomp && let Some(idx) = ext_stomp_slot {
                                    let prev_fs_mode = node.global.footswitch_mode;
                                    let heavy = with_irq_off(|| stomp_targets_heavy_or_switch(node, idx));
                                    if heavy {
                                        flush_pending_bank_save(node, &mut pending_bank_save);
                                        begin_preset_switch(node);
                                    }
                                    let out = if heavy {
                                        node.trigger_stomp_slot(idx, true, None, now_ms)
                                    } else {
                                        with_irq_off(|| node.trigger_stomp_slot(idx, true, None, now_ms))
                                    };
                                    if heavy || out.switched_preset {
                                        finish_switch_fade_in(node);
                                    }
                                    apply_midi_outcome_side_effects(
                                        node,
                                        bt,
                                        &mut panel,
                                        &mut pending_bank_save,
                                        &mut global_save_due_ms,
                                        &mut ui_dirty,
                                        &mut full_clear_next,
                                        now_ms,
                                        prev_fs_mode,
                                        &out,
                                    );
                                }
                            }
                            if node.global.ext_jack_mode == 0
                                && (falling & (controls_uart::SW_EXT_FS1 | controls_uart::SW_EXT_FS2)) != 0
                                && node.global.footswitch_mode == 1
                            {
                                let idx = if (falling & controls_uart::SW_EXT_FS1) != 0 { 2 } else { 3 };
                                if with_irq_off(|| node.midi_cfg.stomps[idx].enabled && node.midi_cfg.stomps[idx].behavior == 1) {
                                    let prev_fs_mode = node.global.footswitch_mode;
                                    let out = with_irq_off(|| node.trigger_stomp_slot(idx, false, None, now_ms));
                                    apply_midi_outcome_side_effects(
                                        node,
                                        bt,
                                        &mut panel,
                                        &mut pending_bank_save,
                                        &mut global_save_due_ms,
                                        &mut ui_dirty,
                                        &mut full_clear_next,
                                        now_ms,
                                        prev_fs_mode,
                                        &out,
                                    );
                                }
                            }
                            if node.global.ext_jack_mode == 0
                                && (rising & controls_uart::SW_EXT_FS1) != 0
                                && !(node.global.footswitch_mode == 1 && with_irq_off(|| node.midi_cfg.stomps[2].enabled))
                            {
                                flush_pending_bank_save(node, &mut pending_bank_save);
                                let prev_s = node.active_slot;
                                let will_switch = node.ctrl_map.ctrl.first().is_some_and(|c| c.mode == 5);
                                if will_switch {
                                    begin_preset_switch(node);
                                    node.trigger_ctrl_footswitch(0);
                                } else {
                                    with_irq_off(|| node.trigger_ctrl_footswitch(0));
                                }
                                if node.active_slot != prev_s || will_switch {
                                    finish_switch_fade_in(node);
                                }
                                if node.active_slot != prev_s {
                                    let sel = (panel.selected_block as usize).min(BLOCK_COUNT - 1);
                                    let eid = with_irq_off(|| node.dsp.slots[sel].effect_id);
                                    sync_panel_param_menu_eid(&mut panel, eid, false);
                                    global_save_due_ms = Some(now_ms.wrapping_add(500));
                                } else {
                                    with_irq_off(|| node.save_active_to_bank_if_auto());
                                    pending_bank_save = Some((node.active_slot, now_ms.wrapping_add(600)));
                                }
                                ui_dirty = true;
                            }
                            if node.global.ext_jack_mode == 0
                                && (rising & controls_uart::SW_EXT_FS2) != 0
                                && !(node.global.footswitch_mode == 1 && with_irq_off(|| node.midi_cfg.stomps[3].enabled))
                            {
                                flush_pending_bank_save(node, &mut pending_bank_save);
                                let prev_s = node.active_slot;
                                let will_switch = node.ctrl_map.ctrl.get(1).is_some_and(|c| c.mode == 5);
                                if will_switch {
                                    begin_preset_switch(node);
                                    node.trigger_ctrl_footswitch(1);
                                } else {
                                    with_irq_off(|| node.trigger_ctrl_footswitch(1));
                                }
                                if node.active_slot != prev_s || will_switch {
                                    finish_switch_fade_in(node);
                                }
                                if node.active_slot != prev_s {
                                    let sel = (panel.selected_block as usize).min(BLOCK_COUNT - 1);
                                    let eid = with_irq_off(|| node.dsp.slots[sel].effect_id);
                                    sync_panel_param_menu_eid(&mut panel, eid, false);
                                    global_save_due_ms = Some(now_ms.wrapping_add(500));
                                } else {
                                    with_irq_off(|| node.save_active_to_bank_if_auto());
                                    pending_bank_save = Some((node.active_slot, now_ms.wrapping_add(600)));
                                }
                                ui_dirty = true;
                            }
                            if (rising & controls_uart::SW_DRUM) != 0 {
                                drum_press_ms = Some(now_ms);
                                drum_hold_triggered = false;
                            }
                            if (rising & controls_uart::SW_BT) != 0 {
                                panel.bt_active = !panel.bt_active;
                                BT_AUDIO_ACTIVE.store(panel.bt_active, Ordering::Release);
                                bt.set_bt_enabled(panel.bt_active);
                                ui_dirty = true;
                            }
                            if (rising & controls_uart::SW_GLOBAL) != 0 {
                                if panel.page == lpspi::UiPage::CustomMain
                                    && node.global.startup_view == opengp150_core::STARTUP_VIEW_CUSTOM
                                {
                                    let raw_act = with_irq_off(|| node.custom_lcd_screen(0).btn_map[3]);
                                    match opengp150_core::CustomBtnAction::from_u8(raw_act) {
                                        opengp150_core::CustomBtnAction::Auto
                                        | opengp150_core::CustomBtnAction::GlobalSettings => {
                                            panel.nav.record_enter_overlay(panel.page);
                                            panel.page = lpspi::UiPage::GlobalMenu;
                                            panel.global_subpage = None;
                                            panel.global_cursor = 0;
                                            panel.stomp_help_open = false;
                                            panel.param_editing = false;
                                            panel.exp_cal_step = 0;
                                            full_clear_next = true;
                                            ui_dirty = true;
                                        }
                                        opengp150_core::CustomBtnAction::FxGrid2x6
                                        | opengp150_core::CustomBtnAction::OriginalView => {
                                            panel.page = panel.nav.enter_home_from(lpspi::UiPage::CustomMain);
                                            full_clear_next = true;
                                            ui_dirty = true;
                                        }
                                        opengp150_core::CustomBtnAction::QuickKnobEdit => {
                                            panel.nav.record_enter_overlay(lpspi::UiPage::CustomMain);
                                            panel.page = lpspi::UiPage::BlockParams;
                                            panel.param_cursor = 0;
                                            panel.param_scroll = 0;
                                            panel.param_editing = false;
                                            let sel = (panel.selected_block as usize).min(BLOCK_COUNT - 1);
                                            let eid = with_irq_off(|| node.dsp.slots[sel].effect_id);
                                            sync_panel_param_menu_eid(&mut panel, eid, false);
                                            full_clear_next = true;
                                            ui_dirty = true;
                                        }
                                        opengp150_core::CustomBtnAction::StompDeckFssd => {
                                            with_irq_off(|| node.global.footswitch_mode = 1);
                                            panel.page = lpspi::UiPage::StompGig;
                                            panel.nav.sync_main_page(panel.page);
                                            full_clear_next = true;
                                            ui_dirty = true;
                                        }
                                        opengp150_core::CustomBtnAction::Tuner => {
                                            with_irq_off(|| node.tuner.enabled = true);
                                            panel.tuner_page = 0;
                                            panel.nav.record_enter_tuner(panel.page);
                                            full_clear_next = true;
                                            ui_dirty = true;
                                        }
                                        opengp150_core::CustomBtnAction::Looper => {
                                            panel.looper_return_page = panel.page;
                                            panel.nav.record_enter_overlay(panel.page);
                                            panel.page = lpspi::UiPage::Looper;
                                            full_clear_next = true;
                                            ui_dirty = true;
                                        }
                                        opengp150_core::CustomBtnAction::CustomPageNext => {
                                            panel.param_cursor = (panel.param_cursor.wrapping_add(3)) % 24;
                                            full_clear_next = true;
                                            ui_dirty = true;
                                        }
                                        opengp150_core::CustomBtnAction::CustomPagePrev => {
                                            panel.param_cursor = (panel.param_cursor + 21) % 24;
                                            full_clear_next = true;
                                            ui_dirty = true;
                                        }
                                    }
                                } else {
                                if panel.page == lpspi::UiPage::SavePrompt {
                                    with_irq_off(|| {
                                        node.active_slot = panel.save_orig_slot;
                                    });
                                } else if panel.page == lpspi::UiPage::ExpMenu && panel.exp_cal_step == 0 {
                                    if panel.param_editing {
                                        panel.exp_draft.cancel(&with_irq_off(|| node.global));
                                    } else if panel.exp_draft.dirty
                                        && commit_exp_panel_draft(
                                            node,
                                            &mut panel,
                                            exp_smoothed,
                                            exp2_smoothed,
                                        )
                                    {
                                        global_save_due_ms = Some(now_ms.wrapping_add(800));
                                    }
                                }
                                if matches!(
                                    panel.page,
                                    lpspi::UiPage::GlobalMenu
                                        | lpspi::UiPage::GlobalEqMenu
                                        | lpspi::UiPage::QuickKnobMenu
                                        | lpspi::UiPage::ExpMenu
                                        | lpspi::UiPage::AutoTrimWizard
                                        | lpspi::UiPage::HelpGuide
                                ) {
                                    panel.auto_trim_until_ms = 0;
                                    panel.page = panel.nav.pop_return_screen();
                                    panel.global_subpage = None;
                                } else {
                                    panel.nav.record_enter_overlay(panel.page);
                                    panel.page = lpspi::UiPage::GlobalMenu;
                                    panel.global_subpage = None;
                                    panel.global_cursor = 0;
                                }
                                panel.stomp_help_open = false;
                                panel.param_editing = false;
                                panel.exp_cal_step = 0;
                                full_clear_next = true;
                                ui_dirty = true;
                                }
                            }

                            let cal_capture_pressed = panel.page == lpspi::UiPage::ExpMenu
                                && panel.exp_cal_step != 0
                                && (rising
                                    & (controls_uart::SW_PARA_PUSH
                                        | controls_uart::SW_EDIT
                                        | controls_uart::SW_SAVE))
                                    != 0;
                            if cal_capture_pressed {
                                let cal_tgt = panel.exp_cal_target.min(1);
                                let cal_raw = if cal_tgt == 0 { exp_smoothed } else { exp2_smoothed };
                                if panel.exp_cal_step == 1 {
                                    with_irq_off(|| {
                                        if cal_tgt == 0 {
                                            node.global.exp_cal_min = cal_raw;
                                        } else {
                                            node.global.exp2_cal_min = cal_raw;
                                        }
                                    });
                                    panel.exp_cal_step = 2;
                                } else if panel.exp_cal_step == 2 {
                                    let pct = with_irq_off(|| {
                                        let min_v = if cal_tgt == 0 {
                                            node.global.exp_cal_min
                                        } else {
                                            node.global.exp2_cal_min
                                        };
                                        let mut max_v = cal_raw;
                                        if max_v.abs_diff(min_v) < 16 {
                                            max_v = if min_v <= 4079 { min_v + 16 } else { min_v - 16 };
                                        }
                                        if cal_tgt == 0 {
                                            node.global.exp_cal_max = max_v;
                                            let pct = compute_exp_pct(
                                                cal_raw,
                                                node.global.exp_cal_min,
                                                node.global.exp_cal_max,
                                            );
                                            if node.global.exp_source != 1 {
                                                node.apply_exp_pedal(0, pct);
                                            }
                                            pct
                                        } else {
                                            node.global.exp2_cal_max = max_v;
                                            let pct = compute_exp_pct(
                                                cal_raw,
                                                node.global.exp2_cal_min,
                                                node.global.exp2_cal_max,
                                            );
                                            if node.global.ext_jack_mode == 1 && node.global.exp_source != 0 {
                                                node.apply_exp_pedal(2, pct);
                                            }
                                            pct
                                        }
                                    });
                                    if cal_tgt == 0 {
                                        panel.exp_pct = pct;
                                        panel.exp_cal_step = 3;
                                        persist_globals(node);
                                        global_save_due_ms = None;
                                    } else {
                                        panel.exp_cal_step = 0;
                                        panel.exp_draft.begin(&with_irq_off(|| node.global));
                                        panel.exp2_pct = pct;
                                        persist_globals(node);
                                        global_save_due_ms = None;
                                        save_banner_until = now_ms.wrapping_add(1200);
                                        panel.save_banner = true;
                                    }
                                } else {
                                    // Step 3 (EXP1 only): capture heavy toe-press raw ADC value.
                                    with_irq_off(|| {
                                        node.global.exp1_toe_cal_raw = cal_raw.min(4095);
                                    });
                                    panel.exp_cal_step = 0;
                                    panel.exp_draft.begin(&with_irq_off(|| node.global));
                                    persist_globals(node);
                                    global_save_due_ms = None;
                                    save_banner_until = now_ms.wrapping_add(1200);
                                    panel.save_banner = true;
                                }
                                ui_dirty = true;
                            } else {
                                if (rising & controls_uart::SW_SAVE) != 0 {
                                    if panel.page == lpspi::UiPage::SavePrompt {
                                        with_irq_off(|| {
                                            commit_edited_preset_name(
                                                &panel.save_name,
                                                &mut node.active_preset[0x2c..0x3c],
                                            );
                                            node.save_active_to_bank();
                                            node.mark_preset_saved();
                                        });
                                        persist_globals(node);
                                        let saved_ok = persist_active_bank(node);
                                        pending_bank_save = None;
                                        node.flash_diag = flexspi::flash_diag_bytes();
                                        global_save_due_ms = None;
                                        if saved_ok {
                                            save_banner_until = now_ms.wrapping_add(1200);
                                            panel.save_banner = true;
                                        }
                                        panel.page = panel.save_prev_page;
                                        panel.param_editing = false;
                                        full_clear_next = true;
                                    } else {
                                        if panel.page == lpspi::UiPage::ExpMenu && panel.exp_draft.dirty {
                                            if commit_exp_panel_draft(
                                                node,
                                                &mut panel,
                                                exp_smoothed,
                                                exp2_smoothed,
                                            ) {
                                                global_save_due_ms = Some(now_ms.wrapping_add(800));
                                            }
                                            panel.param_editing = false;
                                        }
                                        panel.save_prev_page = match panel.page {
                                            lpspi::UiPage::BlockParams
                                            | lpspi::UiPage::EditChain
                                            | lpspi::UiPage::StompGig
                                            | lpspi::UiPage::CustomMain
                                            | lpspi::UiPage::SetlistDeck => panel.page,
                                            _ => panel.nav.main_view,
                                        };
                                        panel.save_orig_slot = node.active_slot;
                                        panel.save_name =
                                            copy_preset_name_for_edit(&node.active_preset[0x2c..0x3c]);
                                        panel.save_cursor = 0;
                                        panel.param_editing = false;
                                        panel.exp_cal_step = 0;
                                        panel.page = lpspi::UiPage::SavePrompt;
                                        full_clear_next = true;
                                    }
                                    ui_dirty = true;
                                }
                                if (rising & controls_uart::SW_EDIT) != 0 {
                                    match panel.page {
                                        lpspi::UiPage::Home | lpspi::UiPage::BlockParams => {
                                            edit_press_ms = Some(now_ms);
                                            edit_hold_triggered = false;
                                        }
                                        lpspi::UiPage::EditChain => {
                                            let sel = (panel.selected_block as usize).min(BLOCK_COUNT - 1);
                                            let eid = with_irq_off(|| node.dsp.slots[sel].effect_id);
                                            if opengp150_core::is_effect_empty(eid) {
                                                // nothing to toggle
                                            } else {
                                                if slot_is_heavy_asset_cat(eid, sel) {
                                                    begin_preset_switch(node);
                                                    node.toggle_slot_power(sel);
                                                    node.save_active_to_bank_if_auto();
                                                    finish_switch_fade_in(node);
                                                } else {
                                                    with_irq_off(|| {
                                                        node.toggle_slot_power(sel);
                                                        node.save_active_to_bank_if_auto();
                                                    });
                                                }
                                                pending_bank_save = Some((node.active_slot, now_ms.wrapping_add(600)));
                                            }
                                            ui_dirty = true;
                                        }
                                        lpspi::UiPage::GlobalMenu => {
                                            if let Some(cat) = panel.global_subpage {
                                                let item_idx = lpspi::global_subpage_item_idx(cat, panel.global_cursor);
                                                match item_idx {
                                                    12 => {
                                                        panel.page = lpspi::UiPage::GlobalEqMenu;
                                                        panel.param_editing = false;
                                                        full_clear_next = true;
                                                    }
                                                    33 => {
                                                        panel.page = lpspi::UiPage::QuickKnobMenu;
                                                        panel.global_eq_cursor = 0;
                                                        panel.param_editing = false;
                                                        full_clear_next = true;
                                                    }
                                                    13 => {
                                                        panel.page = lpspi::UiPage::ExpMenu;
                                                        panel.exp_draft.begin(&with_irq_off(|| node.global));
                                                        panel.param_editing = false;
                                                        full_clear_next = true;
                                                    }
                                                    24 => {
                                                        panel.page = lpspi::UiPage::Looper;
                                                        panel.param_editing = false;
                                                        full_clear_next = true;
                                                    }
                                                    25 => {
                                                        panel.page = lpspi::UiPage::HelpGuide;
                                                        panel.help_page = 0;
                                                        panel.param_editing = false;
                                                        full_clear_next = true;
                                                    }
                                                    26 => {
                                                        usb1::request_bootloader_reboot();
                                                    }
                                                    27 => {
                                                        panel.page = lpspi::UiPage::AutoTrimWizard;
                                                        panel.auto_trim_until_ms = now_ms.wrapping_add(5000);
                                                        panel.auto_trim_peak = 0.0;
                                                        panel.auto_trim_live_peak = 0.0;
                                                        with_irq_off(|| {
                                                            node.dsp.raw_adc_peak_hold_ui = 0.0;
                                                        });
                                                        panel.param_editing = false;
                                                        full_clear_next = true;
                                                    }
                                                    28 => {
                                                        if !panel.factory_reset_arm {
                                                            panel.factory_reset_arm = true;
                                                        } else {
                                                            panel.factory_reset_arm = false;
                                                            with_irq_off(|| node.perform_factory_reset(2));
                                                            handle_dirty_factory_reset(
                                                                node,
                                                                &mut pending_bank_save,
                                                                &mut global_save_due_ms,
                                                            );
                                                            panel.page = lpspi::UiPage::Home;
                                                            panel.global_subpage = None;
                                                            panel.selected_block = 0;
                                                            panel.param_editing = false;
                                                            full_clear_next = true;
                                                        }
                                                    }
                                                    _ => {
                                                        panel.param_editing = !panel.param_editing;
                                                    }
                                                }
                                            } else {
                                                let cat = panel.global_cursor.min((lpspi::GLOBAL_CATEGORY_COUNT - 1) as u8);
                                                panel.global_subpage = Some(cat);
                                                panel.global_cursor = 0;
                                                panel.param_editing = false;
                                                panel.factory_reset_arm = false;
                                                full_clear_next = true;
                                            }
                                            ui_dirty = true;
                                        }
                                        lpspi::UiPage::GlobalEqMenu => {
                                            panel.param_editing = !panel.param_editing;
                                            ui_dirty = true;
                                        }
                                        lpspi::UiPage::QuickKnobMenu => {
                                            let row = panel.global_eq_cursor as usize;
                                            if row >= 9 {
                                                reset_quick_knob_menu_row(
                                                    node,
                                                    row,
                                                    now_ms,
                                                    &mut global_save_due_ms,
                                                );
                                            } else {
                                                panel.param_editing = !panel.param_editing;
                                            }
                                            ui_dirty = true;
                                        }
                                        lpspi::UiPage::ExpMenu => {
                                            if handle_exp_confirm_button(
                                                node,
                                                &mut panel,
                                                exp_smoothed,
                                                exp2_smoothed,
                                            ) {
                                                global_save_due_ms = Some(now_ms.wrapping_add(800));
                                            }
                                            ui_dirty = true;
                                        }
                                        lpspi::UiPage::SetlistDeck => {
                                            panel.page = panel.nav.enter_home_from(lpspi::UiPage::SetlistDeck);
                                            full_clear_next = true;
                                            ui_dirty = true;
                                        }
                                        lpspi::UiPage::AutoTrimWizard => {
                                            if apply_auto_trim_wizard(
                                                node,
                                                &mut panel,
                                                now_ms,
                                                &mut global_save_due_ms,
                                            ) {
                                                full_clear_next = true;
                                            }
                                            ui_dirty = true;
                                        }
                                        lpspi::UiPage::SavePrompt => {
                                            panel.save_cursor = (panel.save_cursor + 1) % 16;
                                            ui_dirty = true;
                                        }
                                        lpspi::UiPage::Looper => {
                                            with_irq_off(|| node.looper_action(2));
                                            ui_dirty = true;
                                        }
                                        lpspi::UiPage::DrumMenu => {
                                            panel.param_editing = !panel.param_editing;
                                            ui_dirty = true;
                                        }
                                        lpspi::UiPage::HelpGuide => {
                                            panel.help_page =
                                                (panel.help_page + 1) % lpspi::HELP_GUIDE_PAGES;
                                            full_clear_next = true;
                                            ui_dirty = true;
                                        }
                                        lpspi::UiPage::CustomMain => {
                                            let raw_act = with_irq_off(|| node.custom_lcd_screen(0).btn_map[0]);
                                            match opengp150_core::CustomBtnAction::from_u8(raw_act) {
                                                opengp150_core::CustomBtnAction::Auto
                                                | opengp150_core::CustomBtnAction::FxGrid2x6
                                                | opengp150_core::CustomBtnAction::OriginalView => {
                                                    panel.page = panel.nav.enter_home_from(lpspi::UiPage::CustomMain);
                                                    full_clear_next = true;
                                                }
                                                opengp150_core::CustomBtnAction::QuickKnobEdit => {
                                                    panel.nav.record_enter_overlay(lpspi::UiPage::CustomMain);
                                                    panel.page = lpspi::UiPage::BlockParams;
                                                    panel.param_cursor = 0;
                                                    panel.param_scroll = 0;
                                                    panel.param_editing = false;
                                                    let sel = (panel.selected_block as usize).min(BLOCK_COUNT - 1);
                                                    let eid = with_irq_off(|| node.dsp.slots[sel].effect_id);
                                                    sync_panel_param_menu_eid(&mut panel, eid, false);
                                                    full_clear_next = true;
                                                }
                                                opengp150_core::CustomBtnAction::StompDeckFssd => {
                                                    with_irq_off(|| node.global.footswitch_mode = 1);
                                                    panel.page = lpspi::UiPage::StompGig;
                                                    panel.nav.sync_main_page(panel.page);
                                                    full_clear_next = true;
                                                }
                                                opengp150_core::CustomBtnAction::Tuner => {
                                                    with_irq_off(|| node.tuner.enabled = true);
                                                    panel.tuner_page = 0;
                                                    panel.nav.record_enter_tuner(panel.page);
                                                    full_clear_next = true;
                                                }
                                                opengp150_core::CustomBtnAction::Looper => {
                                                    panel.looper_return_page = panel.page;
                                                    panel.nav.record_enter_overlay(panel.page);
                                                    panel.page = lpspi::UiPage::Looper;
                                                    full_clear_next = true;
                                                }
                                                opengp150_core::CustomBtnAction::GlobalSettings => {
                                                    panel.nav.record_enter_overlay(panel.page);
                                                    panel.page = lpspi::UiPage::GlobalMenu;
                                                    panel.global_subpage = None;
                                                    panel.global_cursor = 0;
                                                    full_clear_next = true;
                                                }
                                                opengp150_core::CustomBtnAction::CustomPageNext => {
                                                    panel.param_cursor = (panel.param_cursor.wrapping_add(3)) % 24;
                                                    full_clear_next = true;
                                                }
                                                opengp150_core::CustomBtnAction::CustomPagePrev => {
                                                    panel.param_cursor = (panel.param_cursor + 21) % 24;
                                                    full_clear_next = true;
                                                }
                                            }
                                            ui_dirty = true;
                                        }
                                        lpspi::UiPage::StompGig => {
                                            if panel.stomp_help_open {
                                                panel.stomp_help_open = false;
                                            } else {
                                                panel.page = panel.nav.enter_home_from(lpspi::UiPage::StompGig);
                                            }
                                            full_clear_next = true;
                                            ui_dirty = true;
                                        }
                                    }
                                }
                                if (rising & controls_uart::SW_BACK) != 0 {
                                    if node.tuner.enabled {
                                        with_irq_off(|| {
                                            node.tuner.enabled = false;
                                        });
                                        let ret = panel.nav.pop_tuner_return();
                                        if panel.page != ret {
                                            panel.page = ret;
                                            full_clear_next = true;
                                        }
                                    } else if panel.page == lpspi::UiPage::StompGig && panel.stomp_help_open {
                                        panel.stomp_help_open = false;
                                        full_clear_next = true;
                                    } else if panel.page == lpspi::UiPage::CustomMain {
                                        let raw_act = with_irq_off(|| node.custom_lcd_screen(0).btn_map[2]);
                                        match opengp150_core::CustomBtnAction::from_u8(raw_act) {
                                            opengp150_core::CustomBtnAction::Auto => {}
                                            opengp150_core::CustomBtnAction::FxGrid2x6
                                            | opengp150_core::CustomBtnAction::OriginalView => {
                                                panel.page = panel.nav.enter_home_from(lpspi::UiPage::CustomMain);
                                                full_clear_next = true;
                                            }
                                            opengp150_core::CustomBtnAction::QuickKnobEdit => {
                                                panel.nav.record_enter_overlay(lpspi::UiPage::CustomMain);
                                                panel.page = lpspi::UiPage::BlockParams;
                                                panel.param_cursor = 0;
                                                panel.param_scroll = 0;
                                                panel.param_editing = false;
                                                let sel = (panel.selected_block as usize).min(BLOCK_COUNT - 1);
                                                let eid = with_irq_off(|| node.dsp.slots[sel].effect_id);
                                                sync_panel_param_menu_eid(&mut panel, eid, false);
                                                full_clear_next = true;
                                            }
                                            opengp150_core::CustomBtnAction::StompDeckFssd => {
                                                with_irq_off(|| node.global.footswitch_mode = 1);
                                                panel.page = lpspi::UiPage::StompGig;
                                                panel.nav.sync_main_page(panel.page);
                                                full_clear_next = true;
                                            }
                                            opengp150_core::CustomBtnAction::Tuner => {
                                                with_irq_off(|| node.tuner.enabled = true);
                                                panel.tuner_page = 0;
                                                panel.nav.record_enter_tuner(panel.page);
                                                full_clear_next = true;
                                            }
                                            opengp150_core::CustomBtnAction::Looper => {
                                                panel.looper_return_page = panel.page;
                                                panel.nav.record_enter_overlay(panel.page);
                                                panel.page = lpspi::UiPage::Looper;
                                                full_clear_next = true;
                                            }
                                            opengp150_core::CustomBtnAction::GlobalSettings => {
                                                panel.nav.record_enter_overlay(panel.page);
                                                panel.page = lpspi::UiPage::GlobalMenu;
                                                panel.global_subpage = None;
                                                panel.global_cursor = 0;
                                                full_clear_next = true;
                                            }
                                            opengp150_core::CustomBtnAction::CustomPageNext => {
                                                panel.param_cursor = (panel.param_cursor.wrapping_add(3)) % 24;
                                                full_clear_next = true;
                                            }
                                            opengp150_core::CustomBtnAction::CustomPagePrev => {
                                                panel.param_cursor = (panel.param_cursor + 21) % 24;
                                                full_clear_next = true;
                                            }
                                        }
                                    } else if panel.page == lpspi::UiPage::StompGig {
                                        // Stay on FSSD — BACK must never jump into Home / Original.
                                    } else if panel.page == lpspi::UiPage::ExpMenu
                                        && panel.exp_cal_step != 0
                                    {
                                        panel.exp_cal_step = 0;
                                        panel.exp_draft.begin(&with_irq_off(|| node.global));
                                    } else if panel.page == lpspi::UiPage::ExpMenu && panel.param_editing {
                                        panel.exp_draft.cancel(&with_irq_off(|| node.global));
                                        panel.param_editing = false;
                                    } else if panel.page == lpspi::UiPage::QuickKnobMenu && panel.param_editing {
                                        panel.param_editing = false;
                                    } else if matches!(
                                        panel.page,
                                        lpspi::UiPage::ExpMenu
                                            | lpspi::UiPage::GlobalEqMenu
                                            | lpspi::UiPage::QuickKnobMenu
                                            | lpspi::UiPage::HelpGuide
                                    ) {
                                        if panel.page == lpspi::UiPage::QuickKnobMenu {
                                            panel.global_subpage = Some(5);
                                        }
                                        if panel.page == lpspi::UiPage::ExpMenu && panel.exp_draft.dirty {
                                            if commit_exp_panel_draft(
                                                node,
                                                &mut panel,
                                                exp_smoothed,
                                                exp2_smoothed,
                                            ) {
                                                global_save_due_ms = Some(now_ms.wrapping_add(800));
                                            }
                                        }
                                        panel.page = lpspi::UiPage::GlobalMenu;
                                        panel.param_editing = false;
                                        full_clear_next = true;
                                    } else if panel.page == lpspi::UiPage::SavePrompt {
                                        with_irq_off(|| {
                                            node.active_slot = panel.save_orig_slot;
                                        });
                                        panel.page = panel.save_prev_page;
                                        panel.param_editing = false;
                                        full_clear_next = true;
                                    } else if panel.page == lpspi::UiPage::Home {
                                        if node.global.footswitch_mode == 4 {
                                            panel.page = lpspi::UiPage::SetlistDeck;
                                            panel.stomp_help_open = false;
                                            panel.param_editing = false;
                                            full_clear_next = true;
                                        } else if let Some(target) = panel.nav.back_from_home(node.global.footswitch_mode) {
                                            panel.page = target;
                                            panel.stomp_help_open = false;
                                            panel.param_editing = false;
                                            full_clear_next = true;
                                        }
                                    } else if panel.page == lpspi::UiPage::AutoTrimWizard {
                                        panel.auto_trim_until_ms = 0;
                                        panel.global_subpage = Some(1);
                                        panel.page = lpspi::UiPage::GlobalMenu;
                                        panel.param_editing = false;
                                        full_clear_next = true;
                                    } else if panel.page == lpspi::UiPage::GlobalMenu && panel.factory_reset_arm {
                                        panel.factory_reset_arm = false;
                                    } else if panel.page == lpspi::UiPage::GlobalMenu && panel.param_editing {
                                        panel.param_editing = false;
                                    } else if panel.page == lpspi::UiPage::GlobalMenu && panel.global_subpage.is_some() {
                                        let cat = panel.global_subpage.unwrap_or(0);
                                        panel.global_subpage = None;
                                        panel.global_cursor = cat.min((lpspi::GLOBAL_CATEGORY_COUNT - 1) as u8);
                                        panel.param_editing = false;
                                        panel.factory_reset_arm = false;
                                        full_clear_next = true;
                                    } else {
                                        let ret = panel.nav.pop_return_screen();
                                        if panel.page != ret {
                                            panel.page = ret;
                                            panel.global_subpage = None;
                                            panel.stomp_help_open = false;
                                            panel.param_editing = false;
                                            panel.exp_cal_step = 0;
                                            panel.factory_reset_arm = false;
                                            full_clear_next = true;
                                        }
                                    }
                                    ui_dirty = true;
                                }
                                if (rising & controls_uart::SW_PARA_PUSH) != 0 {
                                    if node.tuner.enabled {
                                        panel.tuner_page ^= 1;
                                        ui_dirty = true;
                                    } else {
                                    match panel.page {
                                        lpspi::UiPage::CustomMain => {
                                            panel.stomp_help_open = false;
                                            panel.param_editing = false;
                                            let raw_act = with_irq_off(|| node.custom_lcd_screen(0).btn_map[1]);
                                            match opengp150_core::CustomBtnAction::from_u8(raw_act) {
                                                opengp150_core::CustomBtnAction::Auto
                                                | opengp150_core::CustomBtnAction::QuickKnobEdit => {
                                                    panel.nav.record_enter_overlay(lpspi::UiPage::CustomMain);
                                                    panel.page = lpspi::UiPage::BlockParams;
                                                    panel.param_cursor = 0;
                                                    panel.param_scroll = 0;
                                                    let sel = (panel.selected_block as usize).min(BLOCK_COUNT - 1);
                                                    let eid = with_irq_off(|| node.dsp.slots[sel].effect_id);
                                                    sync_panel_param_menu_eid(&mut panel, eid, false);
                                                    full_clear_next = true;
                                                }
                                                opengp150_core::CustomBtnAction::FxGrid2x6
                                                | opengp150_core::CustomBtnAction::OriginalView => {
                                                    panel.page = panel.nav.enter_home_from(lpspi::UiPage::CustomMain);
                                                    full_clear_next = true;
                                                }
                                                opengp150_core::CustomBtnAction::StompDeckFssd => {
                                                    with_irq_off(|| node.global.footswitch_mode = 1);
                                                    panel.page = lpspi::UiPage::StompGig;
                                                    panel.nav.sync_main_page(panel.page);
                                                    full_clear_next = true;
                                                }
                                                opengp150_core::CustomBtnAction::Tuner => {
                                                    with_irq_off(|| node.tuner.enabled = true);
                                                    panel.tuner_page = 0;
                                                    panel.nav.record_enter_tuner(panel.page);
                                                    full_clear_next = true;
                                                }
                                                opengp150_core::CustomBtnAction::Looper => {
                                                    panel.looper_return_page = panel.page;
                                                    panel.nav.record_enter_overlay(panel.page);
                                                    panel.page = lpspi::UiPage::Looper;
                                                    full_clear_next = true;
                                                }
                                                opengp150_core::CustomBtnAction::GlobalSettings => {
                                                    panel.nav.record_enter_overlay(panel.page);
                                                    panel.page = lpspi::UiPage::GlobalMenu;
                                                    panel.global_subpage = None;
                                                    panel.global_cursor = 0;
                                                    full_clear_next = true;
                                                }
                                                opengp150_core::CustomBtnAction::CustomPageNext => {
                                                    panel.param_cursor = (panel.param_cursor.wrapping_add(3)) % 24;
                                                    full_clear_next = true;
                                                }
                                                opengp150_core::CustomBtnAction::CustomPagePrev => {
                                                    panel.param_cursor = (panel.param_cursor + 21) % 24;
                                                    full_clear_next = true;
                                                }
                                            }
                                        }
                                        lpspi::UiPage::StompGig if panel.stomp_help_open => {
                                            panel.stomp_help_open = false;
                                            full_clear_next = true;
                                        }
                                        lpspi::UiPage::StompGig => {
                                            panel.stomp_help_open = false;
                                            panel.page = panel.nav.enter_home_from(lpspi::UiPage::StompGig);
                                            panel.param_editing = false;
                                            full_clear_next = true;
                                        }
                                        lpspi::UiPage::Home => {
                                            panel.stomp_help_open = false;
                                            panel.nav.record_enter_overlay(lpspi::UiPage::Home);
                                            panel.page = lpspi::UiPage::BlockParams;
                                            panel.param_cursor = 0;
                                            panel.param_scroll = 0;
                                            panel.ext_host_cursor = 0;
                                            panel.param_editing = false;
                                            let sel = (panel.selected_block as usize).min(BLOCK_COUNT - 1);
                                            let eid = with_irq_off(|| node.dsp.slots[sel].effect_id);
                                            sync_panel_param_menu_eid(&mut panel, eid, false);
                                            full_clear_next = true;
                                        }
                                        lpspi::UiPage::BlockParams if external_page => {
                                            if panel.ext_host_cursor == 0 {
                                                panel.ext_host.load_selected();
                                            }
                                        }
                                        lpspi::UiPage::BlockParams => {
                                            let sel = (panel.selected_block as usize).min(BLOCK_COUNT - 1);
                                            let eid = with_irq_off(|| node.dsp.slots[sel].effect_id);
                                            if opengp150_core::is_rotary_block_edit(
                                                with_irq_off(|| node.global.startup_view),
                                                eid,
                                                sel,
                                            ) {
                                                let count = effect_param_descs(eid, sel).len();
                                                let total_pages = count.div_ceil(3).max(1);
                                                let next_page =
                                                    ((panel.param_cursor as usize / 3) + 1)
                                                        % total_pages;
                                                panel.param_cursor = (next_page * 3)
                                                    .min(count.saturating_sub(1)) as u8;
                                                panel.param_editing = false;
                                            } else {
                                                panel.param_editing = !panel.param_editing;
                                            }
                                        }
                                        lpspi::UiPage::EditChain => {
                                            let sel = (panel.selected_block as usize).min(BLOCK_COUNT - 1);
                                            let was_empty = with_irq_off(|| {
                                                let eid = node.dsp.slots[sel].effect_id;
                                                if opengp150_core::is_effect_empty(eid) {
                                                    true
                                                } else {
                                                    node.toggle_slot_power(sel);
                                                    node.save_active_to_bank_if_auto();
                                                    false
                                                }
                                            });
                                            if !was_empty {
                                                pending_bank_save = Some((node.active_slot, now_ms.wrapping_add(600)));
                                            }
                                        }
                                        lpspi::UiPage::GlobalMenu => {
                                            if let Some(cat) = panel.global_subpage {
                                                let cur = lpspi::global_subpage_item_idx(cat, panel.global_cursor);
                                                if cur == 12 {
                                                    panel.page = lpspi::UiPage::GlobalEqMenu;
                                                    panel.param_editing = false;
                                                    full_clear_next = true;
                                                } else if cur == 33 {
                                                    panel.page = lpspi::UiPage::QuickKnobMenu;
                                                    panel.global_eq_cursor = 0;
                                                    panel.param_editing = false;
                                                    full_clear_next = true;
                                                } else if cur == 13 {
                                                    panel.page = lpspi::UiPage::ExpMenu;
                                                    panel.exp_draft.begin(&with_irq_off(|| node.global));
                                                    panel.param_editing = false;
                                                    full_clear_next = true;
                                                } else if cur == 24 {
                                                    panel.page = lpspi::UiPage::Looper;
                                                    panel.param_editing = false;
                                                    full_clear_next = true;
                                                } else if cur == 25 {
                                                    panel.page = lpspi::UiPage::HelpGuide;
                                                    panel.help_page = 0;
                                                    panel.param_editing = false;
                                                    full_clear_next = true;
                                                } else if cur == 26 {
                                                    usb1::request_bootloader_reboot();
                                                } else if cur == 27 {
                                                    panel.page = lpspi::UiPage::AutoTrimWizard;
                                                    panel.auto_trim_until_ms = now_ms.wrapping_add(5000);
                                                    panel.auto_trim_peak = 0.0;
                                                    panel.auto_trim_live_peak = 0.0;
                                                    with_irq_off(|| {
                                                        node.dsp.raw_adc_peak_hold_ui = 0.0;
                                                    });
                                                    panel.param_editing = false;
                                                    full_clear_next = true;
                                                } else if cur == 28 {
                                                    if !panel.factory_reset_arm {
                                                        panel.factory_reset_arm = true;
                                                    } else {
                                                        panel.factory_reset_arm = false;
                                                        with_irq_off(|| node.perform_factory_reset(2));
                                                        handle_dirty_factory_reset(
                                                            node,
                                                            &mut pending_bank_save,
                                                            &mut global_save_due_ms,
                                                        );
                                                        panel.page = lpspi::UiPage::Home;
                                                        panel.global_subpage = None;
                                                        panel.selected_block = 0;
                                                        panel.param_editing = false;
                                                        full_clear_next = true;
                                                    }
                                                } else if matches!(cur, 2 | 3 | 7 | 11 | 14 | 15 | 16 | 18 | 19 | 20 | 21 | 22 | 23 | 29 | 31 | 32 | 34 | 35 | 36 | 37 | 38 | 39 | 40) {
                                                    let (_, should_persist) = apply_global_panel_step(
                                                        node, &mut panel, bt, cur, 1,
                                                    );
                                                    if should_persist {
                                                        global_save_due_ms = Some(now_ms.wrapping_add(800));
                                                    }
                                                } else {
                                                    panel.param_editing = !panel.param_editing;
                                                }
                                            } else {
                                                let cat = panel.global_cursor.min((lpspi::GLOBAL_CATEGORY_COUNT - 1) as u8);
                                                panel.global_subpage = Some(cat);
                                                panel.global_cursor = 0;
                                                panel.param_editing = false;
                                                panel.factory_reset_arm = false;
                                                full_clear_next = true;
                                            }
                                        }
                                        lpspi::UiPage::GlobalEqMenu => {
                                            let cur = panel.global_eq_cursor as usize;
                                            if matches!(cur, 0 | 1 | 4 | 14) {
                                                if with_irq_off(|| adjust_global_eq_item(node, cur, 1)) {
                                                    global_save_due_ms = Some(now_ms.wrapping_add(800));
                                                }
                                            } else {
                                                panel.param_editing = !panel.param_editing;
                                            }
                                        }
                                        lpspi::UiPage::QuickKnobMenu => {
                                            let row = panel.global_eq_cursor as usize;
                                            if row >= 9 {
                                                reset_quick_knob_menu_row(
                                                    node,
                                                    row,
                                                    now_ms,
                                                    &mut global_save_due_ms,
                                                );
                                            } else {
                                                panel.param_editing = !panel.param_editing;
                                            }
                                        }
                                        lpspi::UiPage::ExpMenu => {
                                            if handle_exp_confirm_button(
                                                node,
                                                &mut panel,
                                                exp_smoothed,
                                                exp2_smoothed,
                                            ) {
                                                global_save_due_ms = Some(now_ms.wrapping_add(800));
                                            }
                                        }
                                        lpspi::UiPage::SetlistDeck => {
                                            panel.page = panel.nav.enter_home_from(lpspi::UiPage::SetlistDeck);
                                            full_clear_next = true;
                                        }
                                        lpspi::UiPage::AutoTrimWizard => {
                                            if apply_auto_trim_wizard(
                                                node,
                                                &mut panel,
                                                now_ms,
                                                &mut global_save_due_ms,
                                            ) {
                                                full_clear_next = true;
                                            }
                                        }
                                        lpspi::UiPage::SavePrompt => {
                                            panel.save_cursor = (panel.save_cursor + 1) % 16;
                                        }
                                        lpspi::UiPage::Looper => {
                                            with_irq_off(|| node.looper_action(2));
                                        }
                                        lpspi::UiPage::DrumMenu => {
                                            match panel.drum_cursor {
                                                0 => {
                                                    let packed = with_irq_off(|| {
                                                        node.drum.enabled = !node.drum.enabled;
                                                        if node.drum.enabled && node.drum.sync {
                                                            node.dsp.tempo_bpm =
                                                                node.drum.bpm.clamp(40, 250);
                                                        }
                                                        node.drum.pack_u32()
                                                    });
                                                    DRUM_STATE_PACKED.store(packed, Ordering::Release);
                                                }
                                                5 => {
                                                    let packed = with_irq_off(|| {
                                                        node.set_drum_sync(!node.drum.sync);
                                                        node.drum.pack_u32()
                                                    });
                                                    DRUM_STATE_PACKED.store(packed, Ordering::Release);
                                                }
                                                _ => {
                                                    panel.param_editing = !panel.param_editing;
                                                }
                                            }
                                        }
                                        lpspi::UiPage::HelpGuide => {
                                            panel.help_page =
                                                (panel.help_page + 1) % lpspi::HELP_GUIDE_PAGES;
                                            full_clear_next = true;
                                        }
                                    }
                                    ui_dirty = true;
                                    }
                                }
                            }
                        }
                    } else {
                        prev_sw = raw_sw;
                    }

                    // Long-press EDIT (>= 450 ms) opens Chain & Routing Editor
                    if (stable_sw & controls_uart::SW_EDIT) != 0
                        && !edit_hold_triggered
                        && edit_press_ms.is_some_and(|t0| now_ms.wrapping_sub(t0) >= 450)
                        && matches!(
                            panel.page,
                            lpspi::UiPage::Home | lpspi::UiPage::BlockParams
                        )
                    {
                        edit_hold_triggered = true;
                        edit_press_ms = None;
                        panel.nav.record_enter_overlay(panel.page);
                        panel.page = lpspi::UiPage::EditChain;
                        panel.param_editing = false;
                        full_clear_next = true;
                        ui_dirty = true;
                    }

                    // Long-press DRUM (>= 450 ms) toggles on-device Drum / Metronome / Global BPM menu
                    if (stable_sw & controls_uart::SW_DRUM) != 0
                        && !drum_hold_triggered
                        && drum_press_ms.is_some_and(|t0| now_ms.wrapping_sub(t0) >= 450)
                    {
                        drum_hold_triggered = true;
                        drum_press_ms = None;
                        if panel.page == lpspi::UiPage::DrumMenu {
                            panel.page = panel.nav.pop_return_screen();
                        } else {
                            panel.nav.record_enter_overlay(panel.page);
                            panel.page = lpspi::UiPage::DrumMenu;
                        }
                        panel.param_editing = false;
                        panel.stomp_help_open = false;
                        full_clear_next = true;
                        ui_dirty = true;
                    }

                    // Shared deterministic FootswitchCtrl (Tuner [A]Mute/Byp [B]Exit, Hold FSB=Mode, Hold FSA=Tap Tempo)
                    let fs_mask = (u8::from((stable_sw & controls_uart::SW_FS_A) != 0) * opengp150_core::fs_ctrl::FS_BIT_A)
                        | (u8::from((stable_sw & controls_uart::SW_FS_B) != 0) * opengp150_core::fs_ctrl::FS_BIT_B);
                    let fs_ctx = match panel.page {
                        lpspi::UiPage::StompGig | lpspi::UiPage::CustomMain => opengp150_core::fs_ctrl::FsContext::StompDeck,
                        lpspi::UiPage::Looper => opengp150_core::fs_ctrl::FsContext::Looper,
                        lpspi::UiPage::DrumMenu => opengp150_core::fs_ctrl::FsContext::Drum,
                        _ => opengp150_core::fs_ctrl::FsContext::Normal,
                    };
                    let mom_mask = with_irq_off(|| {
                        let m0 = u8::from(node.midi_cfg.stomps[0].enabled && node.midi_cfg.stomps[0].behavior == 1)
                            * opengp150_core::fs_ctrl::FS_BIT_A;
                        let m1 = u8::from(node.midi_cfg.stomps[1].enabled && node.midi_cfg.stomps[1].behavior == 1)
                            * opengp150_core::fs_ctrl::FS_BIT_B;
                        m0 | m1
                    });
                    let fs_act = fs_ctrl.update_with_config(
                        fs_mask,
                        now_ms,
                        fs_ctx,
                        node.tuner.enabled,
                        node.global.footswitch_mode,
                        mom_mask,
                        node.global.fs_ab_hold_mode,
                        node.global.enabled_fs_modes,
                        node.global.hybrid_layout,
                    );
                    match fs_act {
                        opengp150_core::fs_ctrl::FsAction::None => {}
                        opengp150_core::fs_ctrl::FsAction::TunerToggle => {
                            let now_on = with_irq_off(|| {
                                node.tuner.enabled = !node.tuner.enabled;
                                node.tuner.enabled
                            });
                            if now_on {
                                panel.tuner_page = 0;
                                panel.nav.record_enter_tuner(panel.page);
                                if !lpspi::LcdNavState::is_main(panel.page) {
                                    panel.page = panel.nav.main_view;
                                    panel.param_editing = false;
                                    panel.exp_cal_step = 0;
                                    full_clear_next = true;
                                }
                            } else {
                                let ret = panel.nav.pop_tuner_return();
                                if panel.page != ret {
                                    panel.page = ret;
                                    full_clear_next = true;
                                }
                            }
                            ui_dirty = true;
                        }
                        opengp150_core::fs_ctrl::FsAction::TunerMuteBypassToggle => {
                            with_irq_off(|| {
                                node.tuner.mode = if node.tuner.mode == 2 { 0 } else { 2 };
                            });
                            ui_dirty = true;
                        }
                        opengp150_core::fs_ctrl::FsAction::TunerExit => {
                            with_irq_off(|| {
                                node.tuner.enabled = false;
                            });
                            let ret = panel.nav.pop_tuner_return();
                            if panel.page != ret {
                                panel.page = ret;
                                full_clear_next = true;
                            }
                            ui_dirty = true;
                        }
                        opengp150_core::fs_ctrl::FsAction::CycleQuickMode(_next_mode) => {
                            let eff_mode = with_irq_off(|| {
                                let m = opengp150_core::fs_ctrl::FootswitchCtrl::next_enabled_mode(
                                    node.global.footswitch_mode,
                                    node.global.enabled_fs_modes,
                                );
                                node.global.footswitch_mode = m;
                                m
                            });
                            panel.page = match eff_mode {
                                1 => lpspi::UiPage::StompGig,
                                4 => lpspi::UiPage::SetlistDeck,
                                _ if node.global.startup_view == opengp150_core::STARTUP_VIEW_CUSTOM => {
                                    lpspi::UiPage::CustomMain
                                }
                                _ => lpspi::UiPage::Home,
                            };
                            panel.nav.sync_main_page(panel.page);
                            panel.mode_toast_code = eff_mode;
                            panel.mode_toast_until_ms = now_ms.wrapping_add(opengp150_core::fs_ctrl::MODE_TOAST_MS);
                            panel.stomp_help_open = false;
                            panel.param_editing = false;
                            full_clear_next = true;
                            fs_b_flash_until_ms = now_ms.wrapping_add(300);
                            global_save_due_ms = Some(now_ms.wrapping_add(500));
                            ui_dirty = true;
                        }
                        opengp150_core::fs_ctrl::FsAction::CycleAllMode => {
                            let in_looper = panel.page == lpspi::UiPage::Looper;
                            let (next_mode, enter_looper) =
                                opengp150_core::fs_ctrl::FootswitchCtrl::next_cycle_all_mode_filtered(
                                    node.global.footswitch_mode,
                                    in_looper,
                                    node.global.enabled_fs_modes,
                                );
                            if enter_looper {
                                panel.looper_return_page = panel.page;
                                panel.nav.record_enter_overlay(panel.page);
                                panel.page = lpspi::UiPage::Looper;
                                panel.mode_toast_code = 5;
                            } else {
                                with_irq_off(|| {
                                    node.global.footswitch_mode = next_mode;
                                });
                                panel.page = match next_mode {
                                    1 => lpspi::UiPage::StompGig,
                                    4 => lpspi::UiPage::SetlistDeck,
                                    _ if node.global.startup_view == opengp150_core::STARTUP_VIEW_CUSTOM => {
                                        lpspi::UiPage::CustomMain
                                    }
                                    _ => lpspi::UiPage::Home,
                                };
                                panel.nav.sync_main_page(panel.page);
                                panel.mode_toast_code = next_mode;
                                global_save_due_ms = Some(now_ms.wrapping_add(500));
                            }
                            panel.mode_toast_until_ms = now_ms.wrapping_add(opengp150_core::fs_ctrl::MODE_TOAST_MS);
                            panel.stomp_help_open = false;
                            panel.param_editing = false;
                            full_clear_next = true;
                            ui_dirty = true;
                        }
                        opengp150_core::fs_ctrl::FsAction::HybridStompSceneToggle => {
                            let has_fsb_stomp = with_irq_off(|| node.midi_cfg.stomps[1].enabled);
                            if has_fsb_stomp {
                                let prev_fs_mode = node.global.footswitch_mode;
                                let out = with_irq_off(|| node.trigger_stomp_slot(1, true, None, now_ms));
                                apply_midi_outcome_side_effects(
                                    node,
                                    bt,
                                    &mut panel,
                                    &mut pending_bank_save,
                                    &mut global_save_due_ms,
                                    &mut ui_dirty,
                                    &mut full_clear_next,
                                    now_ms,
                                    prev_fs_mode,
                                    &out,
                                );
                            } else {
                                let next_sc = if node.active_scenes.active_scene == 0 { 1 } else { 0 };
                                PENDING_SCENE_IDX.store(next_sc, Ordering::Release);
                                pending_bank_save = Some((node.active_slot, now_ms.wrapping_add(600)));
                                ui_dirty = true;
                            }
                        }
                        opengp150_core::fs_ctrl::FsAction::TapTempoHit => {
                            with_irq_off(|| {
                                node.apply_tap_tempo(9, now_ms);
                            });
                            ui_dirty = true;
                        }
                        opengp150_core::fs_ctrl::FsAction::TapTempoTimeout => {
                            ui_dirty = true;
                        }
                        opengp150_core::fs_ctrl::FsAction::ToggleLooperPage => {
                            if panel.page == lpspi::UiPage::Looper {
                                let ret = panel.looper_return_page;
                                panel.page = if ret == lpspi::UiPage::Looper {
                                    panel.nav.pop_return_screen()
                                } else {
                                    ret
                                };
                            } else {
                                panel.looper_return_page = panel.page;
                                panel.nav.record_enter_overlay(panel.page);
                                panel.page = lpspi::UiPage::Looper;
                                panel.mode_toast_code = 5;
                                panel.mode_toast_until_ms = now_ms.wrapping_add(opengp150_core::fs_ctrl::MODE_TOAST_MS);
                            }
                            panel.param_editing = false;
                            full_clear_next = true;
                            ui_dirty = true;
                        }
                        opengp150_core::fs_ctrl::FsAction::LooperAction(code) => {
                            with_irq_off(|| node.looper_action(code));
                            ui_dirty = true;
                        }
                        opengp150_core::fs_ctrl::FsAction::DrumToggle => {
                            let packed = with_irq_off(|| {
                                node.drum.enabled = !node.drum.enabled;
                                if node.drum.enabled && node.drum.sync {
                                    node.dsp.tempo_bpm = node.drum.bpm.clamp(40, 250);
                                }
                                node.drum.pack_u32()
                            });
                            DRUM_STATE_PACKED.store(packed, Ordering::Release);
                            ui_dirty = true;
                        }
                        opengp150_core::fs_ctrl::FsAction::DrumTap => {
                            let packed = with_irq_off(|| {
                                node.apply_drum_tap_tempo(now_ms);
                                node.drum.pack_u32()
                            });
                            DRUM_STATE_PACKED.store(packed, Ordering::Release);
                            ui_dirty = true;
                        }
                        opengp150_core::fs_ctrl::FsAction::StepPreset(delta) => {
                            flush_pending_bank_save(node, &mut pending_bank_save);
                            if with_irq_off(|| node.global.footswitch_mode == 4) {
                                begin_preset_switch(node);
                                let _ = node.step_setlist_song(delta as i32);
                                finish_switch_fade_in(node);
                                full_clear_next = true;
                            } else {
                                step_preset_glitch_free(node, delta);
                            }
                            emit_pc_feedback_if_enabled(node, bt);
                            let sel = (panel.selected_block as usize).min(BLOCK_COUNT - 1);
                            let eid = with_irq_off(|| node.dsp.slots[sel].effect_id);
                            sync_panel_param_menu_eid(&mut panel, eid, false);
                            global_save_due_ms = Some(now_ms.wrapping_add(500));
                            ui_dirty = true;
                        }
                        opengp150_core::fs_ctrl::FsAction::StepScene(delta) => {
                            let next = (node.active_scenes.active_scene + delta)
                                % (opengp150_core::SCENE_COUNT as u8);
                            PENDING_SCENE_IDX.store(next, Ordering::Release);
                            pending_bank_save = Some((node.active_slot, now_ms.wrapping_add(600)));
                            ui_dirty = true;
                        }
                        opengp150_core::fs_ctrl::FsAction::StompPress(idx) => {
                            let prev_fs_mode = node.global.footswitch_mode;
                            let heavy = with_irq_off(|| stomp_targets_heavy_or_switch(node, idx));
                            if heavy {
                                flush_pending_bank_save(node, &mut pending_bank_save);
                                begin_preset_switch(node);
                            }
                            let out_press = if heavy {
                                node.trigger_stomp_slot(idx, true, None, now_ms)
                            } else {
                                with_irq_off(|| node.trigger_stomp_slot(idx, true, None, now_ms))
                            };
                            if heavy || out_press.switched_preset {
                                finish_switch_fade_in(node);
                            }
                            apply_midi_outcome_side_effects(
                                node,
                                bt,
                                &mut panel,
                                &mut pending_bank_save,
                                &mut global_save_due_ms,
                                &mut ui_dirty,
                                &mut full_clear_next,
                                now_ms,
                                prev_fs_mode,
                                &out_press,
                            );
                        }
                        opengp150_core::fs_ctrl::FsAction::StompRelease(idx) => {
                            let prev_fs_mode = node.global.footswitch_mode;
                            let heavy = with_irq_off(|| stomp_targets_heavy_or_switch(node, idx));
                            let out_rel = if heavy {
                                node.trigger_stomp_slot(idx, false, None, now_ms)
                            } else {
                                with_irq_off(|| node.trigger_stomp_slot(idx, false, None, now_ms))
                            };
                            apply_midi_outcome_side_effects(
                                node,
                                bt,
                                &mut panel,
                                &mut pending_bank_save,
                                &mut global_save_due_ms,
                                &mut ui_dirty,
                                &mut full_clear_next,
                                now_ms,
                                prev_fs_mode,
                                &out_rel,
                            );
                        }
                    }

                    // Deferred non-RT work after an atomic ISR scene swap (zero audio mute!).
                    if SCENE_UI_DIRTY.swap(false, Ordering::AcqRel) {
                        if SCENE_NEED_ASSET_SYNC.swap(false, Ordering::AcqRel) {
                            node.pending_scene_asset_sync = true;
                        }
                        pending_bank_save = Some((node.active_slot, now_ms.wrapping_add(600)));
                        ui_dirty = true;
                    }
                    // Push unsolicited Scene-Sync event over USB-MIDI & BLE whenever scene changed
                    // (footswitch, LCD, MIDI CC#69, Setlist, USB, BLE).
                    push_pending_scene_sync(node, bt);
                    if node.pending_scene_asset_sync {
                        node.pending_scene_asset_sync = false;
                        with_irq_off(|| {
                            node.sync_active_nam_and_cab_assets();
                        });
                        ui_dirty = true;
                    }

                    // Poll 3.5mm MIC/PHONES jack detect (GPIO1[22], 100 ms debounce) & keep TRS/TRRS pins synced.
                    let hp_raw = iomuxc::gpio_read_pin(iomuxc::GPIO1_BASE, 22);
                    if hp_raw != hp_plugged_stable {
                        hp_debounce_cnt = hp_debounce_cnt.saturating_add(1);
                        if hp_debounce_cnt >= 10 {
                            hp_plugged_stable = hp_raw;
                            HP_PLUGGED_STATE.store(hp_raw, Ordering::Relaxed);
                            hp_debounce_cnt = 0;
                            apply_headphone_jack_pins(hp_plugged_stable, node.global.hp_mode);
                            node.mute_gpio_state = read_mute_gpio_state();
                            bt.set_trrs_mic_active(hp_plugged_stable && node.global.hp_mode == 1);
                        }
                    } else {
                        hp_debounce_cnt = 0;
                        if node.global.hp_mode != last_hp_mode {
                            last_hp_mode = node.global.hp_mode;
                            apply_headphone_jack_pins(hp_plugged_stable, last_hp_mode);
                            node.mute_gpio_state = read_mute_gpio_state();
                            bt.set_trrs_mic_active(hp_plugged_stable && last_hp_mode == 1);
                        }
                    }

                    if now_ms.wrapping_sub(last_audio_wd_ms) >= 200 {
                        last_audio_wd_ms = now_ms;
                        let cur_blocks = ISR_ALIVE_BLOCKS.load(Ordering::Relaxed);
                        if cur_blocks == last_audio_blocks {
                            audio_stall_ticks = audio_stall_ticks.saturating_add(1);
                            sai_codec::clear_sai1_errors();
                            edma::clear_all_errors();
                            if audio_stall_ticks >= 2 && audio_recoveries < 8 {
                                audio_stall_ticks = 0;
                                audio_recoveries = audio_recoveries.saturating_add(1);
                                // Retry codec master mode on recovery #1; only fall back to SAI1 master on #2+.
                                if audio_recoveries >= 2 && !sai_master_mode {
                                    sai_master_mode = true;
                                }
                                with_irq_off(|| {
                                    clocks::set_audio_pll_rate(HW_SAMPLE_RATE);
                                    codec_status = sai_codec::init_codecs(
                                        clocks::current_cpu_hz(),
                                        HW_MCLK_HZ,
                                        HW_SAMPLE_RATE,
                                        !sai_master_mode,
                                    );
                                    node.codec_regs = [
                                        codec_status.es8156_reg12,
                                        codec_status.es8156_reg13,
                                        codec_status.adc_pga_reg,
                                        codec_status.adc_ctl1_reg,
                                    ];
                                    sai_codec::init_sai1_i2s(
                                        HW_MCLK_HZ,
                                        HW_SAMPLE_RATE,
                                        true,
                                        sai_master_mode,
                                    );
                                    let dma_tx = DMA_TX_BUF.borrow_mut();
                                    let dma_rx = DMA_RX_BUF.borrow_mut();
                                    dma_tx.fill(0);
                                    dma_rx.fill(0);
                                    sai_codec::start_sai1_edma(
                                        dma_tx.as_ptr(),
                                        dma_rx.as_mut_ptr(),
                                        DMA_TX_WORDS as u16,
                                        DMA_RX_WORDS as u16,
                                    );
                                    let (vr12, vr13) =
                                        sai_codec::verify_disable_dac_automute(clocks::current_cpu_hz());
                                    if vr12 != 0xFF {
                                        codec_status.es8156_reg12 = vr12;
                                        node.codec_regs[0] = vr12;
                                    }
                                    if vr13 != 0xFF {
                                        codec_status.es8156_reg13 = vr13;
                                        node.codec_regs[1] = vr13;
                                    }
                                });
                            }
                        } else {
                            last_audio_blocks = cur_blocks;
                            audio_stall_ticks = 0;
                        }
                        let (hp_flags, hp_mode_diag) = read_hp_diag_flags(node.global.hp_mode);
                        let pmu_ext = controls_uart::pmu_ext_diag();
                        let pmu_mode_ok = (pmu_ext.flags & 0x20) != 0;
                        let pmu_chg_now = node.battery_charging;
                        let (uac_in_alt, uac_out_alt, _, _) = usb1::uac2_diag();
                        let bt_pk = f32::from_bits(ATOMIC_BT_I2S_PEAK_BITS.swap(0, Ordering::AcqRel));
                        let aux_pk = f32::from_bits(ATOMIC_AUX_I2S_PEAK_BITS.swap(0, Ordering::AcqRel));
                        let bt_i2s_sig = bt_pk > 0.00005;
                        let aux_i2s_sig = aux_pk > 0.00005;
                        let bt_diag_flags = (u8::from(bt.link_up))
                            | (u8::from(bt.bt_audio_connected || bt_i2s_sig) << 1)
                            | (u8::from(bt.ble_connected) << 2)
                            | (u8::from(pmu_mode_ok) << 3)
                            | (u8::from(bt.bt_audio_status != 0 || bt.ble_status != 0) << 4);
                        let hp_and_bt_flags = (hp_flags & 0x07) | ((bt_diag_flags & 0x1F) << 3);
                        let extra_hi_nibble = (u8::from(bt.rx_rmt_packets > 0))
                            | (u8::from(bt_i2s_sig) << 1)
                            | (u8::from(aux_i2s_sig) << 2)
                            | (u8::from(BT_AUDIO_ACTIVE.load(Ordering::Relaxed)) << 3);
                        let mode_and_pmu = (hp_mode_diag & 0x03)
                            | ((uac_in_alt & 0x03) << 2)
                            | ((uac_out_alt & 0x03) << 4)
                            | (u8::from(pmu_ext.ack_count > 0) << 6)
                            | (u8::from(pmu_chg_now) << 7);
                        let (gpio1_10, rx_to, tx_to) = lpspi::lpspi1_diag_state();
                        let bt_diag_now = bt.bt_diag_bytes(gpio1_10, rx_to, tx_to);
                        let bt_corr_word = BT_CORR_PACKED.load(Ordering::Relaxed);
                        let bt_corr_bytes = bt_corr_word.to_le_bytes();
                        let had_ov = AUDIO_HAD_OVERRUN.load(Ordering::Acquire);
                        let ov_hold = had_ov
                            && now_ms.wrapping_sub(AUDIO_LAST_OVERRUN_MS.load(Ordering::Relaxed))
                                < 1500;
                        if had_ov && !ov_hold {
                            AUDIO_HAD_OVERRUN.store(false, Ordering::Release);
                        }
                        let cur_cpu = with_irq_off(|| node.dsp.measured_cpu_pct);
                        let cur_warn = if cur_cpu >= 88.0 || ov_hold {
                            2u8
                        } else if cur_cpu >= 70.0 {
                            1u8
                        } else {
                            0u8
                        };
                        let cur_cpu_px = (((cur_cpu.clamp(0.0, 100.0) * 24.0) / 100.0) + 0.5) as u8;
                        let cur_cpu_px = cur_cpu_px.clamp(1, 24);
                        if cur_warn != last_dsp_warn || cur_cpu_px != last_cpu_bar_px {
                            last_dsp_warn = cur_warn;
                            last_cpu_bar_px = cur_cpu_px;
                            passive_ui_dirty = true;
                        }
                        with_irq_off(|| {
                            node.midi_router.clock.expire_if_stale(now_ms);
                            node.pmu_raw = pmu_ext.raw_rx;
                            node.pmu_raw_len = pmu_ext.raw_len;
                            node.pmu_status = pmu_ext.status;
                            node.pmu_flags = pmu_ext.flags;
                            node.pmu_aux = pmu_ext.aux_u16;
                            node.pmu_tx = pmu_ext.tx_count;
                            node.pmu_ack = pmu_ext.ack_count;
                            node.audio_diag = sai_codec::audio_hw_diag_bytes(
                                codec_status,
                                sai_master_mode,
                                audio_recoveries,
                                hp_and_bt_flags,
                                mode_and_pmu,
                                extra_hi_nibble,
                            );
                            node.mute_gpio_state = read_mute_gpio_state();
                            node.bt_diag = bt_diag_now;
                            node.bt_corr = [
                                bt_corr_bytes[0] as i8,
                                bt_corr_bytes[1] as i8,
                                bt_corr_bytes[2] as i8,
                            ];
                            node.bt_corr_valid = bt_corr_bytes[3] != 0;
                        });
                    }

                    if !node.bulk.is_active() && !node.bulk_commit_pending {
                        let (lcd_dirty, lcd_activate) = with_irq_off(|| {
                            let d = node.pending_lcd_layout_save;
                            let a = node.pending_lcd_view_activate;
                            node.pending_lcd_layout_save = false;
                            node.pending_lcd_view_activate = false;
                            (d, a)
                        });
                        if lcd_activate {
                            let target_main = lpspi::LcdNavState::new_for_boot(
                                node.global.startup_view,
                                node.global.footswitch_mode,
                            )
                            .main_view;
                            panel.nav.set_main_view(target_main);
                            panel.page = target_main;
                            panel.stomp_help_open = false;
                            panel.param_editing = false;
                            full_clear_next = true;
                            ui_dirty = true;
                        }
                        if lcd_dirty {
                            global_save_due_ms = Some(now_ms.wrapping_add(400));
                            ui_dirty = true;
                        }
                        if let Some(due) = global_save_due_ms
                            && now_ms.wrapping_sub(due) < 0x8000_0000
                        {
                            persist_globals(node);
                            global_save_due_ms = None;
                        }
                        if let Some((dirty_slot, due)) = pending_bank_save
                            && now_ms.wrapping_sub(due) < 0x8000_0000
                        {
                            if node.global.auto_save_preset {
                                let _ = persist_bank_slot(node, dirty_slot);
                            }
                            pending_bank_save = None;
                        }
                    }

                    if panel.save_banner && now_ms.wrapping_sub(save_banner_until) < 0x8000_0000 {
                        panel.save_banner = false;
                        ui_dirty = true;
                    }

                    // Bluetooth blue LED (`GPIO2[15]`): ON only when BT is active.
                    controls_uart::set_panel_led(panel.bt_active);

                    let usb_ok = usb1::is_configured();
                    if usb_ok != last_usb_ok {
                        last_usb_ok = usb_ok;
                        ui_dirty = true;
                    }
                    // Gate Dynamics Gain Reduction metering strictly to the Edit Screen of Comp/NR blocks.
                    let lcd_gr_slot = if panel.page == lpspi::UiPage::BlockParams {
                        let sel = (panel.selected_block as usize).min(BLOCK_COUNT - 1);
                        let eid = with_irq_off(|| node.dsp.slots[sel].effect_id);
                        if opengp150_core::is_dynamics_effect(eid, sel) {
                            Some(sel)
                        } else {
                            None
                        }
                    } else {
                        None
                    };
                    node.set_lcd_gr_slot(lcd_gr_slot);

                    if panel.active_knob_flash != 0xFF
                        && now_ms.wrapping_sub(panel.active_knob_flash_until_ms) < 0x8000_0000
                    {
                        panel.active_knob_flash = 0xFF;
                        passive_ui_dirty = true;
                    }

                    if now_ms.wrapping_sub(last_meter_ms) >= 75 {
                        last_meter_ms = now_ms;
                        let meter_block_peak = opengp150_core::dsp::sanitize_meter_peak(
                            f32::from_bits(ATOMIC_METER_PEAK_BITS.swap(0, Ordering::AcqRel)),
                        );
                        let in_block_peak = opengp150_core::dsp::sanitize_meter_peak(
                            f32::from_bits(ATOMIC_INPUT_PEAK_BITS.swap(0, Ordering::AcqRel)),
                        );
                        if ATOMIC_OUTPUT_CLIP.swap(false, Ordering::AcqRel) {
                            meter_clip_latched = true;
                            meter_clip_until_ms = now_ms.wrapping_add(1500);
                        }
                        if ATOMIC_ADC_RAIL_CLIP.swap(false, Ordering::AcqRel) || in_block_peak >= 0.96 {
                            in_clip_latched = true;
                            in_clip_until_ms = now_ms.wrapping_add(1500);
                        }
                        if !meter_env.is_finite() {
                            meter_env = 0.0;
                        }
                        if !in_meter_env.is_finite() {
                            in_meter_env = 0.0;
                        }
                        meter_env = meter_block_peak.max(meter_env * 0.78).clamp(0.0, 4.0);
                        in_meter_env = in_block_peak.max(in_meter_env * 0.78).clamp(0.0, 4.0);
                        if meter_env < 0.002 {
                            meter_env = 0.0;
                        }
                        if in_meter_env < 0.002 {
                            in_meter_env = 0.0;
                        }
                        let prev_clip = meter_clip_latched;
                        let prev_in_clip = in_clip_latched;
                        if meter_clip_latched && now_ms.wrapping_sub(meter_clip_until_ms) < 0x8000_0000 {
                            meter_clip_latched = false;
                        }
                        if in_clip_latched && now_ms.wrapping_sub(in_clip_until_ms) < 0x8000_0000 {
                            in_clip_latched = false;
                        }
                        let next_pct = if meter_clip_latched {
                            100
                        } else {
                            peak_to_meter_pct(meter_env)
                        };
                        let next_in_pct = if in_clip_latched {
                            100
                        } else {
                            peak_to_meter_pct(in_meter_env)
                        };
                        if next_in_pct >= in_peak_hold {
                            in_peak_hold = next_in_pct;
                            in_peak_hold_until_ms = now_ms.wrapping_add(650);
                        } else if now_ms.wrapping_sub(in_peak_hold_until_ms) < 0x8000_0000 {
                            in_peak_hold = in_peak_hold.saturating_sub(6).max(next_in_pct);
                        }
                        if next_pct >= out_peak_hold {
                            out_peak_hold = next_pct;
                            out_peak_hold_until_ms = now_ms.wrapping_add(650);
                        } else if now_ms.wrapping_sub(out_peak_hold_until_ms) < 0x8000_0000 {
                            out_peak_hold = out_peak_hold.saturating_sub(6).max(next_pct);
                        }
                        let any_meter_changed = next_pct != meter_level_pct
                            || meter_clip_latched != prev_clip
                            || next_in_pct != panel.input_meter_level
                            || in_clip_latched != prev_in_clip
                            || in_peak_hold != panel.input_meter_peak
                            || out_peak_hold != panel.output_meter_peak;
                        if matches!(
                            panel.page,
                            lpspi::UiPage::Home
                                | lpspi::UiPage::StompGig
                                | lpspi::UiPage::CustomMain
                        ) && any_meter_changed
                        {
                            passive_ui_dirty = true;
                        }
                        meter_level_pct = next_pct;
                        panel.input_meter_level = next_in_pct;
                        panel.input_meter_peak = in_peak_hold;
                        panel.input_meter_clip = in_clip_latched;
                        panel.output_meter_peak = out_peak_hold;

                        if lcd_gr_slot.is_some() {
                            let cur_gr_x10 = with_irq_off(|| {
                                ((-node.active_gr_db()).clamp(0.0, 30.0) * 10.0 + 0.5) as u16
                            });
                            if cur_gr_x10 != last_gr_x10 {
                                last_gr_x10 = cur_gr_x10;
                                passive_ui_dirty = true;
                            }
                        } else {
                            last_gr_x10 = 0;
                        }
                    }
                    if node.tuner.enabled {
                        if now_ms.wrapping_sub(last_tuner_ms) >= 40 {
                            last_tuner_ms = now_ms;
                            let dec_buf = TUNER_DEC4_BUF.borrow_mut();
                            let (sr, a4, off_c, flat) = with_irq_off(|| {
                                node.dsp.snapshot_tuner_decimated4(dec_buf);
                                (
                                    node.dsp.sample_rate,
                                    node.tuner.a4_hz,
                                    node.tuner.offset_cents,
                                    node.tuner.flat_semitones,
                                )
                            });
                            let pitch = opengp150_core::dsp::DspEngine::detect_pitch_decimated4_ext(
                                dec_buf, sr, a4, off_c, flat,
                            );
                            let changed = with_irq_off(|| {
                                if let Some((f, n, o, c)) = pitch {
                                    tuner_miss_cnt = 0;
                                    let ch = node.tuner.note_idx != n
                                        || node.tuner.octave != o
                                        || node.tuner.cents != c;
                                    node.tuner.freq_hz = f;
                                    node.tuner.note_idx = n;
                                    node.tuner.octave = o;
                                    node.tuner.cents = c;
                                    ch
                                } else {
                                    tuner_miss_cnt = tuner_miss_cnt.saturating_add(1);
                                    if tuner_miss_cnt >= 8 && node.tuner.note_idx != 255 {
                                        node.tuner.freq_hz = 0.0;
                                        node.tuner.note_idx = 255;
                                        node.tuner.octave = 0;
                                        node.tuner.cents = 0;
                                        true
                                    } else {
                                        false
                                    }
                                }
                            });
                            if changed {
                                ui_dirty = true;
                            }
                        }
                        if now_ms.wrapping_sub(last_ui_ms) >= 100 {
                            ui_dirty = true;
                        }
                    } else {
                        tuner_miss_cnt = 0;
                    }
                    if panel.cpu_guard_banner
                        && now_ms.wrapping_sub(cpu_guard_until_ms) < 0x8000_0000
                    {
                        panel.cpu_guard_banner = false;
                        ui_dirty = true;
                    }
                    if panel.page == lpspi::UiPage::Looper
                        && !matches!(
                            node.looper.state,
                            opengp150_core::looper::LooperState::Empty
                                | opengp150_core::looper::LooperState::Stopped
                        )
                        && now_ms.wrapping_sub(last_looper_ui_ms) >= 150
                    {
                        last_looper_ui_ms = now_ms;
                        passive_ui_dirty = true;
                    }
                    let elapsed_ui = now_ms.wrapping_sub(last_ui_ms);
                    let passive_min_ms = if panel.page == lpspi::UiPage::CustomMain {
                        90
                    } else {
                        75
                    };
                    if (ui_dirty && (full_clear_next || elapsed_ui >= 30))
                        || (passive_ui_dirty && !lcd_flush_pending && elapsed_ui >= passive_min_ms)
                    {
                        last_ui_ms = now_ms;
                        let clear = full_clear_next;
                        full_clear_next = false;
                        ui_dirty = false;
                        passive_ui_dirty = false;
                        lcd_flush_pending = render_ui(
                            node,
                            usb_ok,
                            false,
                            clear,
                            exp_smoothed,
                            exp2_smoothed,
                            meter_level_pct,
                            meter_clip_latched,
                            &panel,
                        );
                    } else if lcd_flush_pending {
                        lcd_flush_pending = lpspi::lcd_flush_pending_slice();
                        did_work = true;
                    }
                }

                // 7) Peak-aware thermal-guarded Auto-Boost DVFS governor (`528 <-> 600 <-> 720 <-> 792 MHz`).
                let (cur_blk, cur_mode, cur_overruns, cur_isr_cyc) = with_irq_off(|| {
                    (
                        node.dsp.blocks_processed,
                        node.global.cpu_mode,
                        node.dsp.overrun_skips,
                        node.dsp.isr_cycles,
                    )
                });
                let mode_changed = cur_mode != dvfs_last_mode;
                let overrun_jumped = cur_overruns != dvfs_prev_overruns;
                let rec_jumped = audio_recoveries != dvfs_prev_recoveries;
                let live_peak = AUDIO_WINDOW_PEAK_CYC.load(Ordering::Relaxed);
                let live_budget = clocks::current_block_budget_cycles().max(1);
                let spike_urgent = cur_mode == 0
                    && ((live_peak as u64) * 1000 > (live_budget as u64) * 650);
                if mode_changed
                    || overrun_jumped
                    || rec_jumped
                    || spike_urgent
                    || now_ms.wrapping_sub(dvfs_last_eval_ms) >= 10
                {
                    dvfs_last_eval_ms = now_ms;
                    dvfs_last_mode = cur_mode;
                    let window_peak = AUDIO_WINDOW_PEAK_CYC.swap(0, Ordering::AcqRel).max(cur_isr_cyc);
                    let die_c = clocks::tempmon_read_celsius();
                    let pmu_now_flags = controls_uart::pmu_ext_diag().flags;
                    let ext_pwr_now = ((pmu_now_flags & 0x09) != 0) && ((pmu_now_flags & 0x04) == 0);
                    let batt_mv_now = with_irq_off(|| {
                        node.dsp.die_temp_c = die_c;
                        node.bat_mv
                    });
                    let (next_cap, tripped_guard) = opengp150_core::pmu::evaluate_thermal_batt_cap(
                        dvfs_thermal_cap,
                        die_c,
                        ext_pwr_now,
                        batt_mv_now,
                    );
                    dvfs_thermal_cap = next_cap;
                    if tripped_guard && cur_mode == 5 {
                        panel.cpu_guard_banner = true;
                        cpu_guard_until_ms = now_ms.wrapping_add(4_000);
                        ui_dirty = true;
                    }
                    let disp_budget =
                        clocks::set_display_budget_for_mode(cur_mode, dvfs_thermal_cap);
                    if mode_changed {
                        with_irq_off(|| {
                            if node.dsp.isr_cycles > 0 {
                                node.dsp.measured_cpu_pct = (((node.dsp.isr_cycles as f32) * 100.0)
                                    / (disp_budget as f32))
                                    .clamp(0.0, 99.9);
                            }
                        });
                        ui_dirty = true;
                    }
                    let cur_mhz = clocks::current_cpu_mhz();
                    dvfs_target_mhz = match cur_mode {
                        1 => 528,
                        2 => 600,
                        3 => 720,
                        4 => 792,
                        5 => 864,
                        _ => {
                            let ceil_mhz = 792u16;
                            let budget = clocks::current_block_budget_cycles().max(1);
                            let peak_pm = ((window_peak as u64) * 1000) / (budget as u64);
                            if overrun_jumped || rec_jumped {
                                dvfs_down_streak = 0;
                                match cur_mhz {
                                    0..=528 => 600,
                                    529..=600 => 720,
                                    _ => ceil_mhz,
                                }
                            } else if peak_pm > 650 {
                                // Fast 0-delay upward step directly to the OPP that keeps single-block peak <= 65%.
                                dvfs_down_streak = 0;
                                let mut picked = ceil_mhz;
                                for cand in [528u16, 600, 720, 792] {
                                    let cand_budget = ((cand as u64) * 1_000_000) / 750;
                                    if ((window_peak as u64) * 1000) <= cand_budget * 650 {
                                        picked = cand;
                                        break;
                                    }
                                }
                                picked.max(cur_mhz).min(ceil_mhz)
                            } else {
                                let lower_mhz = match cur_mhz {
                                    757..=u16::MAX => 720,
                                    661..=756 => 600,
                                    _ => 528,
                                };
                                let lower_budget = ((lower_mhz as u64) * 1_000_000) / 750;
                                let proj_pm = ((window_peak as u64) * 1000) / lower_budget.max(1);
                                if lower_mhz < cur_mhz && proj_pm < 420 {
                                    dvfs_down_streak = dvfs_down_streak.saturating_add(1);
                                    if dvfs_down_streak >= 400 {
                                        dvfs_down_streak = 0;
                                        lower_mhz
                                    } else {
                                        cur_mhz.min(ceil_mhz)
                                    }
                                } else {
                                    dvfs_down_streak = 0;
                                    cur_mhz.min(ceil_mhz)
                                }
                            }
                        }
                    }
                    .min(dvfs_thermal_cap);
                    dvfs_prev_overruns = cur_overruns;
                    dvfs_prev_recoveries = audio_recoveries;
                }
                if cur_blk != dvfs_last_blk {
                    dvfs_last_blk = cur_blk;
                    if dvfs_target_mhz != clocks::current_cpu_mhz() {
                        clocks::ramp_dcdc_for_mhz(dvfs_target_mhz, true);
                        with_irq_off(|| {
                            clocks::set_arm_clock_fast(dvfs_target_mhz);
                            node.dsp.cpu_mhz = clocks::current_cpu_mhz();
                            if node.dsp.isr_cycles > 0 {
                                let disp_budget = clocks::current_display_budget_cycles().max(1);
                                node.dsp.measured_cpu_pct =
                                    (((node.dsp.isr_cycles as f32) * 100.0) / (disp_budget as f32))
                                        .clamp(0.0, 99.9);
                            }
                        });
                        clocks::ramp_dcdc_for_mhz(dvfs_target_mhz, false);
                        ui_dirty = true;
                        did_work = true;
                    }
                }

                let packed_drum = with_irq_off(|| node.drum.pack_u32());
                DRUM_STATE_PACKED.store(packed_drum, Ordering::Release);

                if !did_work {
                    core::arch::asm!("wfi", options(nomem, nostack));
                }
            }
        }
    }
}

#[cfg(not(target_os = "none"))]
fn main() {
    let _ = core::hint::black_box(opengp150_core::SAMPLE_RATE);
}
