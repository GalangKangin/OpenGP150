// SPDX-License-Identifier: GPL-3.0-only
// OpenGP150-Recover — Minimal bare-metal OCRAM SDP payload to restore the GP-150
// 512-byte FlexSPI Configuration Block (FCB) at flash 0x0000_0000 when Sector 0
// was accidentally erased and the pedal boots into NXP ROM `SE Blank RT Family`.

#![cfg_attr(target_os = "none", no_std)]
#![cfg_attr(target_os = "none", no_main)]

#[cfg(not(target_os = "none"))]
fn main() {}

#[cfg(target_os = "none")]
mod app {
    use core::arch::naked_asm;
    use core::panic::PanicInfo;
    use opengp150_core::fcb::{build_gp150_fcb, FcbReadMode, IMXRT_IVT_HEADER};
    use opengp150_recover::bare::{
        disable_watchdogs, dsb, exec_ip_cmd, init_clocks_and_flexspi, isb, read_flash,
        w32, wait_wip_clear, write_status, zero_bss, BootData, BootIvt, Seq, IOMUXC_SNVS_GPR0,
        SCB_AIRCR,
    };

    #[unsafe(link_section = ".boot_data")]
    #[used]
    pub static BOOT_DATA: BootData = BootData {
        start: 0x2020_8000,
        length: 0x1_0000,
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
            entry = sym recover_main,
        );
    }

    unsafe fn ensure_qe_bit() -> (u8, u8) {
        let mut sr1 = [0u8; 1];
        let mut sr2 = [0u8; 1];
        unsafe {
            let _ = exec_ip_cmd(Seq::ReadStatus1, 0, Some(&mut sr1), None);
            if !exec_ip_cmd(Seq::ReadStatus2, 0, Some(&mut sr2), None) {
                return (sr1[0], 0);
            }
            if (sr2[0] & 0x02) != 0 {
                return (sr1[0], sr2[0]);
            }
            let val2 = [sr2[0] | 0x02];
            if exec_ip_cmd(Seq::WriteEnable, 0, None, None)
                && exec_ip_cmd(Seq::WriteStatus2, 0, None, Some(&val2))
            {
                let _ = wait_wip_clear();
            }
            let _ = exec_ip_cmd(Seq::ReadStatus2, 0, Some(&mut sr2), None);
            if (sr2[0] & 0x02) == 0 {
                let both = [sr1[0], sr2[0] | 0x02];
                if exec_ip_cmd(Seq::WriteEnable, 0, None, None)
                    && exec_ip_cmd(Seq::WriteStatus1, 0, None, Some(&both))
                {
                    let _ = wait_wip_clear();
                }
                let _ = exec_ip_cmd(Seq::ReadStatus2, 0, Some(&mut sr2), None);
            }
            (sr1[0], sr2[0])
        }
    }

    unsafe extern "C" {
        static mut __sbss: u32;
        static mut __ebss: u32;
    }

    extern "C" fn recover_main() -> ! {
        unsafe {
            zero_bss(&raw mut __sbss, &raw mut __ebss);
            disable_watchdogs();
            write_status(1, 0, 0, 0, 0, 0);
            init_clocks_and_flexspi();

            let mut id = [0u8; 3];
            if !exec_ip_cmd(Seq::ReadJedecId, 0, Some(&mut id), None)
                || id[0] == 0x00
                || id[0] == 0xFF
            {
                write_status(2, 1, u32::from_le_bytes([id[0], id[1], id[2], 0]), 0, 0, 0);
                loop {
                    core::arch::asm!("wfe");
                }
            }
            let jedec = u32::from_le_bytes([id[0], id[1], id[2], 0]);
            write_status(2, 0, jedec, 0, 0, 0);

            let mut ivt_hdr = [0u8; 4];
            if !read_flash(Seq::ReadSingle03, 0x0010_00, &mut ivt_hdr) {
                write_status(3, 2, jedec, 0, 0, 0);
                loop {
                    core::arch::asm!("wfe");
                }
            }
            let ivt0 = u32::from_le_bytes(ivt_hdr);
            if ivt0 != IMXRT_IVT_HEADER {
                write_status(3, 3, jedec, 0, 0, ivt0);
                loop {
                    core::arch::asm!("wfe");
                }
            }

            let (sr1, sr2) = ensure_qe_bit();
            let mut probe_quad = [0u8; 4];
            let mode = if (sr2 & 0x02) != 0
                && read_flash(Seq::QuadOutput6b, 0x0010_00, &mut probe_quad)
                && u32::from_le_bytes(probe_quad) == IMXRT_IVT_HEADER
            {
                FcbReadMode::QuadOutput6b
            } else {
                let mut probe_fast = [0u8; 4];
                if !read_flash(Seq::FastRead0b, 0x0010_00, &mut probe_fast)
                    || u32::from_le_bytes(probe_fast) != IMXRT_IVT_HEADER
                {
                    write_status(4, 4, jedec, sr1 as u32, sr2 as u32, ivt0);
                    loop {
                        core::arch::asm!("wfe");
                    }
                }
                FcbReadMode::FastRead1b0b
            };
            let verify_seq = match mode {
                FcbReadMode::QuadOutput6b => Seq::QuadOutput6b,
                FcbReadMode::FastRead1b0b => Seq::FastRead0b,
            };
            let target_fcb = build_gp150_fcb(mode);
            write_status(4, 0, jedec, sr1 as u32, sr2 as u32, ivt0);

            let mut cur_fcb = [0u8; 512];
            if !read_flash(Seq::ReadSingle03, 0x0000_00, &mut cur_fcb) {
                write_status(5, 5, jedec, sr1 as u32, sr2 as u32, ivt0);
                loop {
                    core::arch::asm!("wfe");
                }
            }

            if cur_fcb != target_fcb {
                if !exec_ip_cmd(Seq::WriteEnable, 0, None, None)
                    || !exec_ip_cmd(Seq::EraseSector4k, 0x0000_00, None, None)
                    || !wait_wip_clear()
                {
                    write_status(6, 6, jedec, sr1 as u32, sr2 as u32, ivt0);
                    loop {
                        core::arch::asm!("wfe");
                    }
                }

                let mut page = 0usize;
                while page < 2 {
                    let off = page * 256;
                    if !exec_ip_cmd(Seq::WriteEnable, 0, None, None)
                        || !exec_ip_cmd(
                            Seq::PageProgram02,
                            off as u32,
                            None,
                            Some(&target_fcb[off..off + 256]),
                        )
                        || !wait_wip_clear()
                    {
                        write_status(7, 7, jedec, sr1 as u32, sr2 as u32, ivt0);
                        loop {
                            core::arch::asm!("wfe");
                        }
                    }
                    page += 1;
                }
            }

            let mut rb1 = [0u8; 512];
            let mut rb2 = [0u8; 512];
            if !read_flash(Seq::ReadSingle03, 0x0000_00, &mut rb1)
                || !read_flash(verify_seq, 0x0000_00, &mut rb2)
                || rb1 != target_fcb
                || rb2 != target_fcb
            {
                write_status(8, 8, jedec, sr1 as u32, sr2 as u32, ivt0);
                loop {
                    core::arch::asm!("wfe");
                }
            }

            write_status(9, 0, jedec, sr1 as u32, sr2 as u32, ivt0);
            w32(IOMUXC_SNVS_GPR0, 0x5A5A_5A5A);
            let mut delay = 0u32;
            while delay < 500_000 {
                core::hint::spin_loop();
                delay += 1;
            }
            dsb();
            isb();
            w32(SCB_AIRCR, 0x05FA_0004);
            loop {
                core::arch::asm!("wfi");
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
