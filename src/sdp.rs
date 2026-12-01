// SPDX-License-Identifier: GPL-3.0-only
// OpenGP150 — NXP i.MX RT106x ROM Serial Downloader Protocol (SDP) over USB-HID
// (`SE Blank RT Family`, VID `0x1FC9`, PID `0x0135`) for zero-risk Sector 0 FCB recovery.

use crate::link::{Link, TargetLink, discover_ports};
use crate::protocol::{
    CMD_CUSTOM_FL_CLEAR_SR, CMD_CUSTOM_FL_INSPECT, CMD_CUSTOM_FL_REBOOT_BL,
    CMD_CUSTOM_FL_TEST_SECTOR,
};
use opengp150_core::fcb::IMXRT_IVT_HEADER;
use std::time::{Duration, Instant};

pub const SDP_VID: i32 = 0x1FC9;
pub const SDP_PID: i32 = 0x0135;
pub const OCRAM_LOAD_ADDR: u32 = 0x2020_8000;

pub const SDP_OP_READ_REGISTER: u16 = 0x0101;
pub const SDP_OP_WRITE_FILE: u16 = 0x0404;
pub const SDP_OP_ERROR_STATUS: u16 = 0x0505;
pub const SDP_OP_JUMP_ADDRESS: u16 = 0x0B0B;

/// Built-in GPLv3 bare-metal OCRAM recovery image compiled from `opengp150-recover`.
pub const EMBEDDED_RECOVER_FCB_BIN: &[u8] = include_bytes!("../assets/recover_fcb.bin");
/// Built-in GPLv3 bare-metal OCRAM RAM flash-loader compiled from `opengp150-recover --bin flashloader`.
pub const EMBEDDED_FLASHLOADER_BIN: &[u8] = include_bytes!("../assets/flashloader.bin");

pub const FLASHLOADER_BANNER: &str = "OpenGP150-Loader";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SdpRecoveryReport {
    pub hab_status: [u8; 4],
    pub sbmr1: Option<u32>,
    pub sbmr2: Option<u32>,
    pub payload_bytes: usize,
    pub write_status: [u8; 4],
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FlashInspectReport {
    pub sdp: Option<SdpRecoveryReport>,
    pub jedec: [u8; 3],
    pub sr1: u8,
    pub sr2: u8,
    pub sr3: u8,
    pub quad_read_ok: bool,
    pub fcb_bytes: [u8; 4],
    pub app_bytes: [u8; 4],
}

impl FlashInspectReport {
    pub fn jedec_vendor_name(&self) -> &'static str {
        match self.jedec[0] {
            0xEF => "Winbond (0xEF)",
            0xC8 => "GigaDevice (0xC8)",
            0x20 => "XMC / Micron (0x20)",
            0xC2 => "Macronix (0xC2)",
            0x85 => "Puya (0x85)",
            0x9D => "ISSI (0x9D)",
            _ => "Unknown",
        }
    }

    pub fn format_protection_summary(&self) -> String {
        let wip = self.sr1 & 1;
        let wel = (self.sr1 >> 1) & 1;
        let bp = (self.sr1 >> 2) & 0x7;
        let tb = (self.sr1 >> 5) & 1;
        let sec = (self.sr1 >> 6) & 1;
        let srp0 = (self.sr1 >> 7) & 1;

        let srl = self.sr2 & 1;
        let qe = (self.sr2 >> 1) & 1;
        let lb = (self.sr2 >> 3) & 0x7;
        let cmp = (self.sr2 >> 6) & 1;
        let sus = (self.sr2 >> 7) & 1;

        let drv = (self.sr3 >> 5) & 0x3;
        let wps = (self.sr3 >> 2) & 1;
        format!(
            "JEDEC={:02X} {:02X} {:02X} ({}) | SR1=0x{:02X} (SRP0={srp0} SEC={sec} TB={tb} BP={bp:03b} WEL={wel} WIP={wip}) | SR2=0x{:02X} (SUS={sus} CMP={cmp} LB={lb:03b} QE={qe} SRL={srl}) | SR3=0x{:02X} (DRV={drv} WPS={wps}) | quad0x6B_ok={} FCB={:02X?} APP@0x38000={:02X?}",
            self.jedec[0],
            self.jedec[1],
            self.jedec[2],
            self.jedec_vendor_name(),
            self.sr1,
            self.sr2,
            self.sr3,
            self.quad_read_ok,
            self.fcb_bytes,
            self.app_bytes
        )
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FlashUnlockReport {
    pub sr_cleared: bool,
    pub before_sr: [u8; 3],
    pub after_sr: [u8; 3],
    pub sector_test_ok: bool,
    pub erase_ok: bool,
    pub prog_ok: bool,
    pub read03_ok: bool,
    pub read0b_ok: bool,
    pub read6b_ok: bool,
    pub read03_head: [u8; 4],
    pub rebooted_to_bootloader: bool,
}

/// Formats a 17-byte SDP Report ID 1 command frame.
pub fn sdp_cmd_report(opcode: u16, addr: u32, format: u8, count: u32, data: u32) -> [u8; 17] {
    let mut r = [0u8; 17];
    r[0] = 0x01;
    r[1..3].copy_from_slice(&opcode.to_be_bytes());
    r[3..7].copy_from_slice(&addr.to_be_bytes());
    r[7] = format;
    r[8..12].copy_from_slice(&count.to_be_bytes());
    r[12..16].copy_from_slice(&data.to_be_bytes());
    r[16] = 0;
    r
}

/// Formats a 1025-byte SDP Report ID 2 data chunk (`<= 1024` payload bytes).
pub fn sdp_data_report(chunk: &[u8]) -> [u8; 1025] {
    let mut r = [0u8; 1025];
    r[0] = 0x02;
    let n = chunk.len().min(1024);
    r[1..1 + n].copy_from_slice(&chunk[..n]);
    r
}

pub fn sdp_error_status_report() -> [u8; 17] {
    sdp_cmd_report(SDP_OP_ERROR_STATUS, 0, 0, 0, 0)
}

pub fn sdp_read_register_report(addr: u32, bytes: u32) -> [u8; 17] {
    sdp_cmd_report(SDP_OP_READ_REGISTER, addr, 0x20, bytes, 0)
}

pub fn sdp_jump_address_report(addr: u32) -> [u8; 17] {
    sdp_cmd_report(SDP_OP_JUMP_ADDRESS, addr, 0, 0, 0)
}

pub fn sdp_write_file_reports(addr: u32, payload: &[u8]) -> ([u8; 17], Vec<[u8; 1025]>) {
    let cmd = sdp_cmd_report(SDP_OP_WRITE_FILE, addr, 0, payload.len() as u32, 0);
    let data = payload.chunks(1024).map(sdp_data_report).collect();
    (cmd, data)
}

/// Validates that an OCRAM binary starts with a valid i.MX RT IVT header at `0x2020_8000`.
pub fn validate_ocram_ivt(image: &[u8], load_addr: u32) -> Result<(), String> {
    if image.len() < 0x48 {
        return Err(format!("OCRAM recovery image too short ({} bytes)", image.len()));
    }
    let hdr = u32::from_le_bytes(image[0..4].try_into().unwrap());
    let entry = u32::from_le_bytes(image[4..8].try_into().unwrap());
    let boot_data = u32::from_le_bytes(image[16..20].try_into().unwrap());
    let self_ptr = u32::from_le_bytes(image[20..24].try_into().unwrap());
    if hdr != IMXRT_IVT_HEADER {
        return Err(format!(
            "Invalid OCRAM IVT header: expected 0x{IMXRT_IVT_HEADER:08X}, got 0x{hdr:08X}"
        ));
    }
    if self_ptr != load_addr {
        return Err(format!(
            "Invalid OCRAM IVT self pointer: expected 0x{load_addr:08X}, got 0x{self_ptr:08X}"
        ));
    }
    if boot_data != load_addr + 0x20 {
        return Err(format!(
            "Unexpected OCRAM boot_data pointer: 0x{boot_data:08X}"
        ));
    }
    let entry_addr = entry & !1;
    let end_addr = load_addr.saturating_add(image.len() as u32);
    if (entry & 1) == 0 || entry_addr < load_addr + 0x40 || entry_addr >= end_addr {
        return Err(format!(
            "Invalid Thumb entry 0x{entry:08X} outside 0x{:08X}..0x{end_addr:08X}",
            load_addr + 0x40
        ));
    }
    Ok(())
}

/// Extracts a flat OCRAM image (`0x2020_8000..`) from either a compiled `opengp150-recover`
/// ARM ELF32 file or an already-flattened `.bin`.
pub fn load_ocram_image_bytes(bytes: &[u8]) -> Result<(u32, Vec<u8>), String> {
    if bytes.starts_with(b"\x7FELF") {
        extract_ocram_flat_image(bytes)
    } else {
        validate_ocram_ivt(bytes, OCRAM_LOAD_ADDR)?;
        Ok((OCRAM_LOAD_ADDR, bytes.to_vec()))
    }
}

/// Flattens `PT_LOAD` segments at `vaddr >= 0x2020_8000` from an ELF32 ARM executable.
pub fn extract_ocram_flat_image(elf: &[u8]) -> Result<(u32, Vec<u8>), String> {
    if elf.len() < 52 || &elf[0..4] != b"\x7FELF" || elf[4] != 1 || elf[5] != 1 {
        return Err("Expected little-endian ELF32 image".into());
    }
    let e_phoff = u32::from_le_bytes(elf[28..32].try_into().unwrap()) as usize;
    let e_phentsize = u16::from_le_bytes(elf[42..44].try_into().unwrap()) as usize;
    let e_phnum = u16::from_le_bytes(elf[44..46].try_into().unwrap()) as usize;
    if e_phoff + e_phentsize * e_phnum > elf.len() || e_phentsize < 32 {
        return Err("Truncated ELF32 program header table".into());
    }

    let mut segs: Vec<(u32, &[u8])> = Vec::new();
    let mut max_end = OCRAM_LOAD_ADDR;
    for i in 0..e_phnum {
        let off = e_phoff + i * e_phentsize;
        let p_type = u32::from_le_bytes(elf[off..off + 4].try_into().unwrap());
        let p_offset = u32::from_le_bytes(elf[off + 4..off + 8].try_into().unwrap()) as usize;
        let p_vaddr = u32::from_le_bytes(elf[off + 8..off + 12].try_into().unwrap());
        let p_filesz = u32::from_le_bytes(elf[off + 16..off + 20].try_into().unwrap()) as usize;
        if p_type == 1 && p_vaddr >= OCRAM_LOAD_ADDR && p_filesz > 0 {
            let end_off = p_offset
                .checked_add(p_filesz)
                .ok_or_else(|| "ELF segment offset overflow".to_string())?;
            if end_off > elf.len() {
                return Err("Truncated ELF PT_LOAD segment".into());
            }
            let seg_end = p_vaddr
                .checked_add(p_filesz as u32)
                .ok_or_else(|| "ELF virtual address overflow".to_string())?;
            max_end = max_end.max(seg_end);
            segs.push((p_vaddr, &elf[p_offset..end_off]));
        }
    }
    if segs.is_empty() {
        return Err("No PT_LOAD segments found at >= 0x20208000".into());
    }
    let total = (max_end - OCRAM_LOAD_ADDR) as usize;
    if total > 128 * 1024 {
        return Err(format!("OCRAM image exceeds 128 KiB ({total} bytes)"));
    }
    let mut flat = vec![0u8; total];
    for (vaddr, data) in segs {
        let rel = (vaddr - OCRAM_LOAD_ADDR) as usize;
        flat[rel..rel + data.len()].copy_from_slice(data);
    }
    validate_ocram_ivt(&flat, OCRAM_LOAD_ADDR)?;
    Ok((OCRAM_LOAD_ADDR, flat))
}

#[cfg(target_os = "macos")]
mod platform {
    use super::*;
    use std::ffi::c_void;
    use std::ptr;

    type CFTypeRef = *const c_void;
    type CFAllocatorRef = *const c_void;
    type CFMutableDictionaryRef = *mut c_void;
    type CFNumberRef = *const c_void;
    type CFStringRef = *const c_void;
    type CFSetRef = *const c_void;
    type CFRunLoopRef = *const c_void;
    type IOHIDManagerRef = *mut c_void;
    type IOHIDDeviceRef = *mut c_void;
    type IOReturn = i32;
    type CFIndex = isize;

    const K_CF_NUMBER_SINT32_TYPE: CFIndex = 3;
    const K_CF_STRING_ENCODING_UTF8: u32 = 0x0800_0100;
    const K_IOHID_REPORT_TYPE_OUTPUT: u32 = 1;
    const K_IO_RETURN_SUCCESS: IOReturn = 0;

    type InputCallback = unsafe extern "C" fn(
        context: *mut c_void,
        result: IOReturn,
        sender: *mut c_void,
        report_type: u32,
        report_id: u32,
        report: *mut u8,
        report_length: CFIndex,
    );

    #[link(name = "CoreFoundation", kind = "framework")]
    unsafe extern "C" {
        static kCFAllocatorDefault: CFAllocatorRef;
        static kCFTypeDictionaryKeyCallBacks: c_void;
        static kCFTypeDictionaryValueCallBacks: c_void;
        static kCFRunLoopDefaultMode: CFStringRef;
        fn CFDictionaryCreateMutable(
            allocator: CFAllocatorRef,
            capacity: CFIndex,
            key_callbacks: *const c_void,
            value_callbacks: *const c_void,
        ) -> CFMutableDictionaryRef;
        fn CFDictionarySetValue(dict: CFMutableDictionaryRef, key: *const c_void, value: *const c_void);
        fn CFNumberCreate(
            allocator: CFAllocatorRef,
            the_type: CFIndex,
            value_ptr: *const c_void,
        ) -> CFNumberRef;
        fn CFStringCreateWithCString(
            alloc: CFAllocatorRef,
            c_str: *const u8,
            encoding: u32,
        ) -> CFStringRef;
        fn CFRelease(cf: CFTypeRef);
        fn CFSetGetCount(the_set: CFSetRef) -> CFIndex;
        fn CFSetGetValues(the_set: CFSetRef, values: *mut *const c_void);
        fn CFRunLoopGetCurrent() -> CFRunLoopRef;
        fn CFRunLoopRunInMode(mode: CFStringRef, seconds: f64, return_after_source_handled: u8) -> i32;
    }

    #[link(name = "IOKit", kind = "framework")]
    unsafe extern "C" {
        fn IOHIDManagerCreate(allocator: CFAllocatorRef, options: u32) -> IOHIDManagerRef;
        fn IOHIDManagerSetDeviceMatching(manager: IOHIDManagerRef, matching: CFMutableDictionaryRef);
        fn IOHIDManagerScheduleWithRunLoop(
            manager: IOHIDManagerRef,
            run_loop: CFRunLoopRef,
            run_loop_mode: CFStringRef,
        );
        fn IOHIDManagerUnscheduleFromRunLoop(
            manager: IOHIDManagerRef,
            run_loop: CFRunLoopRef,
            run_loop_mode: CFStringRef,
        );
        fn IOHIDManagerOpen(manager: IOHIDManagerRef, options: u32) -> IOReturn;
        fn IOHIDManagerClose(manager: IOHIDManagerRef, options: u32) -> IOReturn;
        fn IOHIDManagerCopyDevices(manager: IOHIDManagerRef) -> CFSetRef;
        fn IOHIDDeviceRegisterInputReportCallback(
            device: IOHIDDeviceRef,
            report: *mut u8,
            report_length: CFIndex,
            callback: Option<InputCallback>,
            context: *mut c_void,
        );
        fn IOHIDDeviceSetReport(
            device: IOHIDDeviceRef,
            report_type: u32,
            report_id: CFIndex,
            report: *const u8,
            report_length: CFIndex,
        ) -> IOReturn;
    }

    struct HidInbox {
        r3: [u8; 64],
        r3_len: usize,
        r4: [u8; 65],
        r4_len: usize,
    }

    impl Default for HidInbox {
        fn default() -> Self {
            Self {
                r3: [0u8; 64],
                r3_len: 0,
                r4: [0u8; 65],
                r4_len: 0,
            }
        }
    }

    unsafe extern "C" fn hid_input_cb(
        context: *mut c_void,
        _result: IOReturn,
        _sender: *mut c_void,
        _report_type: u32,
        report_id: u32,
        report: *mut u8,
        report_length: CFIndex,
    ) {
        if context.is_null() || report.is_null() || report_length <= 0 {
            return;
        }
        let inbox = unsafe { &mut *(context as *mut HidInbox) };
        let len = report_length as usize;
        let slice = unsafe { std::slice::from_raw_parts(report, len) };
        if report_id == 3 {
            let n = len.min(inbox.r3.len());
            inbox.r3[..n].copy_from_slice(&slice[..n]);
            inbox.r3_len = n;
        } else if report_id == 4 {
            let n = len.min(inbox.r4.len());
            inbox.r4[..n].copy_from_slice(&slice[..n]);
            inbox.r4_len = n;
        }
    }

    struct HidSession {
        mgr: IOHIDManagerRef,
        dev: IOHIDDeviceRef,
        _rx_buf: Box<[u8; 128]>,
        inbox: Box<HidInbox>,
    }

    impl HidSession {
        fn open() -> Result<Self, String> {
            unsafe {
                let mgr = IOHIDManagerCreate(kCFAllocatorDefault, 0);
                if mgr.is_null() {
                    return Err("IOHIDManagerCreate failed".into());
                }
                let dict = CFDictionaryCreateMutable(
                    kCFAllocatorDefault,
                    2,
                    &raw const kCFTypeDictionaryKeyCallBacks,
                    &raw const kCFTypeDictionaryValueCallBacks,
                );
                let vid_key = CFStringCreateWithCString(
                    kCFAllocatorDefault,
                    b"VendorID\0".as_ptr(),
                    K_CF_STRING_ENCODING_UTF8,
                );
                let pid_key = CFStringCreateWithCString(
                    kCFAllocatorDefault,
                    b"ProductID\0".as_ptr(),
                    K_CF_STRING_ENCODING_UTF8,
                );
                let vid_val = SDP_VID;
                let pid_val = SDP_PID;
                let vid_num = CFNumberCreate(
                    kCFAllocatorDefault,
                    K_CF_NUMBER_SINT32_TYPE,
                    (&raw const vid_val) as *const c_void,
                );
                let pid_num = CFNumberCreate(
                    kCFAllocatorDefault,
                    K_CF_NUMBER_SINT32_TYPE,
                    (&raw const pid_val) as *const c_void,
                );
                CFDictionarySetValue(dict, vid_key, vid_num);
                CFDictionarySetValue(dict, pid_key, pid_num);
                IOHIDManagerSetDeviceMatching(mgr, dict);
                CFRelease(vid_key);
                CFRelease(pid_key);
                CFRelease(vid_num);
                CFRelease(pid_num);
                CFRelease(dict as CFTypeRef);

                IOHIDManagerScheduleWithRunLoop(mgr, CFRunLoopGetCurrent(), kCFRunLoopDefaultMode);
                let rc = IOHIDManagerOpen(mgr, 0);
                if rc != K_IO_RETURN_SUCCESS {
                    IOHIDManagerUnscheduleFromRunLoop(mgr, CFRunLoopGetCurrent(), kCFRunLoopDefaultMode);
                    CFRelease(mgr as CFTypeRef);
                    return Err(format!("IOHIDManagerOpen failed (IOReturn=0x{rc:08X})"));
                }

                let devs = IOHIDManagerCopyDevices(mgr);
                let mut dev: IOHIDDeviceRef = ptr::null_mut();
                if !devs.is_null() {
                    let count = CFSetGetCount(devs);
                    if count > 0 {
                        let mut ptrs = vec![ptr::null(); count as usize];
                        CFSetGetValues(devs, ptrs.as_mut_ptr());
                        dev = ptrs[0] as IOHIDDeviceRef;
                    }
                    CFRelease(devs as CFTypeRef);
                }

                if dev.is_null() {
                    IOHIDManagerClose(mgr, 0);
                    IOHIDManagerUnscheduleFromRunLoop(mgr, CFRunLoopGetCurrent(), kCFRunLoopDefaultMode);
                    CFRelease(mgr as CFTypeRef);
                    return Err(
                        "No NXP ROM SDP device (`SE Blank RT Family`, 1FC9:0135) found on USB.\n\
                         If the pedal screen is stuck black/purple: unplug USB, hold POWER for ~10s to force power off,\n\
                         plug USB back into your Mac, and turn the GP-150 ON."
                            .into(),
                    );
                }

                let mut rx_buf = Box::new([0u8; 128]);
                let mut inbox = Box::new(HidInbox::default());
                IOHIDDeviceRegisterInputReportCallback(
                    dev,
                    rx_buf.as_mut_ptr(),
                    rx_buf.len() as CFIndex,
                    Some(hid_input_cb),
                    (&raw mut *inbox) as *mut c_void,
                );

                Ok(Self {
                    mgr,
                    dev,
                    _rx_buf: rx_buf,
                    inbox,
                })
            }
        }

        fn send_report(&mut self, report: &[u8]) -> Result<(), String> {
            let report_id = report[0] as CFIndex;
            let rc = unsafe {
                IOHIDDeviceSetReport(
                    self.dev,
                    K_IOHID_REPORT_TYPE_OUTPUT,
                    report_id,
                    report.as_ptr(),
                    report.len() as CFIndex,
                )
            };
            if rc != K_IO_RETURN_SUCCESS {
                return Err(format!("IOHIDDeviceSetReport(id={report_id}) failed: 0x{rc:08X}"));
            }
            Ok(())
        }

        fn wait_reports(&mut self, need_r3: bool, need_r4: bool, timeout_ms: u32) -> bool {
            let steps = (timeout_ms / 5).max(1);
            for _ in 0..steps {
                let have_r3 = !need_r3 || self.inbox.r3_len > 0;
                let have_r4 = !need_r4 || self.inbox.r4_len > 0;
                if have_r3 && have_r4 {
                    return true;
                }
                unsafe {
                    CFRunLoopRunInMode(kCFRunLoopDefaultMode, 0.005, 1);
                }
            }
            (!need_r3 || self.inbox.r3_len > 0) && (!need_r4 || self.inbox.r4_len > 0)
        }

        fn clear_inbox(&mut self) {
            self.inbox.r3_len = 0;
            self.inbox.r4_len = 0;
        }

        fn error_status(&mut self) -> Result<[u8; 4], String> {
            self.clear_inbox();
            let pkt = sdp_error_status_report();
            self.send_report(&pkt)?;
            if !self.wait_reports(true, false, 400) || self.inbox.r3_len < 5 {
                return Err("Timed out waiting for SDP ERROR_STATUS response".into());
            }
            let mut out = [0u8; 4];
            out.copy_from_slice(&self.inbox.r3[1..5]);
            Ok(out)
        }

        fn read_u32(&mut self, addr: u32) -> Result<u32, String> {
            self.clear_inbox();
            let pkt = sdp_read_register_report(addr, 4);
            self.send_report(&pkt)?;
            if !self.wait_reports(true, true, 400) || self.inbox.r4_len < 5 {
                return Err(format!("Timed out reading register 0x{addr:08X}"));
            }
            Ok(u32::from_le_bytes(self.inbox.r4[1..5].try_into().unwrap()))
        }

        fn write_file(&mut self, addr: u32, payload: &[u8]) -> Result<[u8; 4], String> {
            self.clear_inbox();
            let (cmd, chunks) = sdp_write_file_reports(addr, payload);
            self.send_report(&cmd)?;
            for chunk in chunks {
                self.send_report(&chunk)?;
            }
            if !self.wait_reports(true, true, 1000) || self.inbox.r4_len < 5 {
                return Err("Timed out waiting for SDP WRITE_FILE completion status".into());
            }
            let mut st = [0u8; 4];
            st.copy_from_slice(&self.inbox.r4[1..5]);
            Ok(st)
        }

        fn jump_address(&mut self, addr: u32) -> Result<(), String> {
            let pkt = sdp_jump_address_report(addr);
            self.send_report(&pkt)
        }
    }

    impl Drop for HidSession {
        fn drop(&mut self) {
            unsafe {
                let _ = IOHIDDeviceRegisterInputReportCallback(
                    self.dev,
                    self._rx_buf.as_mut_ptr(),
                    self._rx_buf.len() as CFIndex,
                    None,
                    ptr::null_mut(),
                );
                let _ = IOHIDManagerClose(self.mgr, 0);
                IOHIDManagerUnscheduleFromRunLoop(
                    self.mgr,
                    CFRunLoopGetCurrent(),
                    kCFRunLoopDefaultMode,
                );
                CFRelease(self.mgr as CFTypeRef);
            }
        }
    }

    pub fn is_sdp_device_present() -> bool {
        HidSession::open().is_ok()
    }

    fn upload_and_jump_via_sdp(raw: &[u8]) -> Result<SdpRecoveryReport, String> {
        let (load_addr, payload) = load_ocram_image_bytes(raw)?;

        let mut sess = HidSession::open()?;
        let hab = sess.error_status()?;
        if hab != [0x56, 0x78, 0x78, 0x56] {
            return Err(format!(
                "Unexpected HAB status {:02X?}; expected Open ([56, 78, 78, 56])",
                hab
            ));
        }

        let sbmr1 = sess.read_u32(0x400F_8004).ok();
        let sbmr2 = sess.read_u32(0x400F_801C).ok();
        let write_status = sess.write_file(load_addr, &payload)?;
        if write_status != [0x88, 0x88, 0x88, 0x88] {
            return Err(format!(
                "SDP WRITE_FILE returned unexpected status {:02X?} (expected 88 88 88 88)",
                write_status
            ));
        }

        sess.jump_address(load_addr)?;
        Ok(SdpRecoveryReport {
            hab_status: hab,
            sbmr1,
            sbmr2,
            payload_bytes: payload.len(),
            write_status,
        })
    }

    pub fn recover_fcb_via_sdp(custom_payload: Option<&[u8]>) -> Result<SdpRecoveryReport, String> {
        upload_and_jump_via_sdp(custom_payload.unwrap_or(EMBEDDED_RECOVER_FCB_BIN))
    }

    pub fn launch_flashloader_via_sdp(
        custom_payload: Option<&[u8]>,
    ) -> Result<SdpRecoveryReport, String> {
        upload_and_jump_via_sdp(custom_payload.unwrap_or(EMBEDDED_FLASHLOADER_BIN))
    }
}

#[cfg(not(target_os = "macos"))]
mod platform {
    use super::*;

    pub fn is_sdp_device_present() -> bool {
        false
    }

    pub fn recover_fcb_via_sdp(_custom_payload: Option<&[u8]>) -> Result<SdpRecoveryReport, String> {
        Err("USB HID SDP recovery is currently implemented on macOS IOKit only".into())
    }

    pub fn launch_flashloader_via_sdp(
        _custom_payload: Option<&[u8]>,
    ) -> Result<SdpRecoveryReport, String> {
        Err("USB HID SDP flashloader is currently implemented on macOS IOKit only".into())
    }
}

pub use platform::{is_sdp_device_present, launch_flashloader_via_sdp, recover_fcb_via_sdp};

fn info_banner(info: &crate::protocol::CustomFwInfo) -> &str {
    let end = info.banner.iter().position(|&b| b == 0).unwrap_or(info.banner.len());
    std::str::from_utf8(&info.banner[..end]).unwrap_or("<non-utf8>")
}

fn connect_or_launch_flashloader(
    custom_loader: Option<&[u8]>,
) -> Result<(TargetLink, Option<SdpRecoveryReport>), String> {
    if !is_sdp_device_present()
        && let Ok(ports) = discover_ports()
        && ports.iter().any(|p| p.is_gp150)
        && let Ok(raw) = Link::connect(None)
    {
        let mut link = TargetLink::Hardware(raw);
        if let Ok(info) = link.custom_info() {
            let banner = info_banner(&info);
            if banner == FLASHLOADER_BANNER {
                return Ok((link, None));
            }
            return Err(format!(
                "GP-150 is currently running '{banner}', not '{FLASHLOADER_BANNER}' or NXP SDP (1FC9:0135). Put the pedal into SDP mode (1FC9:0135) first."
            ));
        }
    }

    let rep = launch_flashloader_via_sdp(custom_loader)?;
    let deadline = Instant::now() + Duration::from_secs(8);
    let mut last_err = "timed out waiting for OpenGP150-Loader USB-MIDI enumeration".to_string();
    while Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(200));
        match discover_ports() {
            Ok(ports) if ports.iter().any(|p| p.is_gp150) => match Link::connect(None) {
                Ok(raw) => {
                    let mut link = TargetLink::Hardware(raw);
                    match link.custom_info() {
                        Ok(info) => {
                            let banner = info_banner(&info);
                            if banner == FLASHLOADER_BANNER {
                                return Ok((link, Some(rep)));
                            }
                            last_err =
                                format!("unexpected banner '{banner}' on GP-150 MIDI");
                        }
                        Err(e) => last_err = e,
                    }
                }
                Err(e) => last_err = e,
            },
            Ok(_) => {}
            Err(e) => last_err = e,
        }
    }
    Err(last_err)
}

/// Strictly read-only inspection of flash JEDEC ID and SR1/SR2/SR3 via the RAM flash-loader.
pub fn sdp_flash_inspect(custom_loader: Option<&[u8]>) -> Result<FlashInspectReport, String> {
    let (mut link, sdp) = connect_or_launch_flashloader(custom_loader)?;
    let pkt = link
        .command(3, CMD_CUSTOM_FL_INSPECT, &[], true)?
        .ok_or_else(|| "flashloader returned no reply to CMD_CUSTOM_FL_INSPECT".to_string())?;
    if pkt.body.len() < 16 {
        return Err(format!(
            "unexpected CMD_CUSTOM_FL_INSPECT reply length ({} bytes)",
            pkt.body.len()
        ));
    }
    if pkt.body[0] == 0 {
        return Err(format!(
            "flashloader JEDEC/SR read failed (raw JEDEC={:02X?} diag={:02X?})",
            &pkt.body[1..4],
            &pkt.body[4..16]
        ));
    }
    Ok(FlashInspectReport {
        sdp,
        jedec: [pkt.body[1], pkt.body[2], pkt.body[3]],
        sr1: pkt.body[4],
        sr2: pkt.body[5],
        sr3: pkt.body[6],
        quad_read_ok: pkt.body[7] != 0,
        fcb_bytes: pkt.body[8..12].try_into().unwrap(),
        app_bytes: pkt.body[12..16].try_into().unwrap(),
    })
}

/// Explicitly clears flash write-protection bits, verifies Sector `0x38000` erase/program/readback,
/// and optionally reboots into the Valeton Bootloader. Caller must obtain explicit user confirmation
/// after displaying `sdp_flash_inspect` values.
pub fn sdp_flash_unlock_and_test(
    custom_loader: Option<&[u8]>,
    target_sr3: Option<u8>,
    reboot_bootloader: bool,
) -> Result<FlashUnlockReport, String> {
    let (mut link, _) = connect_or_launch_flashloader(custom_loader)?;
    let mut clear_arg = [b'U', b'N', b'L', b'K', 0, 0];
    if let Some(sr3) = target_sr3 {
        clear_arg[4] = 1;
        clear_arg[5] = sr3;
    }
    let clr = link
        .command(3, CMD_CUSTOM_FL_CLEAR_SR, &clear_arg, true)?
        .ok_or_else(|| "flashloader returned no reply to CMD_CUSTOM_FL_CLEAR_SR".to_string())?;
    if clr.body.len() < 7 {
        return Err(format!(
            "unexpected CMD_CUSTOM_FL_CLEAR_SR reply length ({} bytes)",
            clr.body.len()
        ));
    }
    let before_sr = [clr.body[1], clr.body[2], clr.body[3]];
    let after_sr = [clr.body[4], clr.body[5], clr.body[6]];
    let sr_cleared = clr.body[0] != 0
        || ((after_sr[0] & 0xFC) == 0
            && (after_sr[1] & 0x43) == 0x02
            && target_sr3.is_none_or(|t| after_sr[2] == t));

    let tst = link
        .command(3, CMD_CUSTOM_FL_TEST_SECTOR, b"T38K", true)?
        .ok_or_else(|| "flashloader returned no reply to CMD_CUSTOM_FL_TEST_SECTOR".to_string())?;
    if tst.body.len() < 10 {
        return Err(format!(
            "unexpected CMD_CUSTOM_FL_TEST_SECTOR reply length ({} bytes)",
            tst.body.len()
        ));
    }
    let sector_test_ok = tst.body[0] != 0;
    let rebooted_to_bootloader = if reboot_bootloader && sr_cleared && sector_test_ok {
        let _ = link.command(3, CMD_CUSTOM_FL_REBOOT_BL, &[], true);
        true
    } else {
        false
    };

    Ok(FlashUnlockReport {
        sr_cleared,
        before_sr,
        after_sr,
        sector_test_ok,
        erase_ok: tst.body[1] != 0,
        prog_ok: tst.body[2] != 0,
        read03_ok: tst.body[3] != 0,
        read0b_ok: tst.body[4] != 0,
        read6b_ok: tst.body[5] != 0,
        read03_head: tst.body[6..10].try_into().unwrap(),
        rebooted_to_bootloader,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn embedded_recover_fcb_bin_has_valid_imxrt_ivt() {
        validate_ocram_ivt(EMBEDDED_RECOVER_FCB_BIN, OCRAM_LOAD_ADDR)
            .expect("embedded recover_fcb.bin must have a valid OCRAM IVT");
    }

    #[test]
    fn embedded_flashloader_bin_has_valid_imxrt_ivt() {
        validate_ocram_ivt(EMBEDDED_FLASHLOADER_BIN, OCRAM_LOAD_ADDR)
            .expect("embedded flashloader.bin must have a valid OCRAM IVT");
    }

    #[test]
    fn sdp_reports_encode_nxp_wire_format() {
        let cmd = sdp_jump_address_report(0x2020_8000);
        assert_eq!(cmd[0], 0x01);
        assert_eq!(&cmd[1..3], &[0x0B, 0x0B]);
        assert_eq!(&cmd[3..7], &[0x20, 0x20, 0x80, 0x00]);

        let (wf, chunks) = sdp_write_file_reports(0x2020_8000, &[0xAA; 1500]);
        assert_eq!(&wf[1..3], &[0x04, 0x04]);
        assert_eq!(u32::from_be_bytes(wf[8..12].try_into().unwrap()), 1500);
        assert_eq!(chunks.len(), 2);
        assert_eq!(chunks[0][0], 0x02);
        assert_eq!(chunks[0][1024], 0xAA);
        assert_eq!(chunks[1][1 + 475], 0xAA);
        assert_eq!(chunks[1][1 + 476], 0x00);
    }
}
