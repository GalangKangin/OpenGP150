// SPDX-License-Identifier: GPL-3.0-only
// OpenGP150 — Clean-room HTFW firmware container parser, verifier, and read-only unpacker.

use std::fs;
use std::path::Path;

use crate::protocol::{HTFW_NIBBLE_CHUNK, crc16_modbus, lzo1x_compress, lzo1x_decompress};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FlashSafetyVerdict {
    SafeForStockHardware,
    BlockedInvalidIntegrity,
    BlockedExperimentalFirmware,
}

#[derive(Debug, Clone)]
pub struct AppHeaderInfo {
    pub is_custom_ogpf: bool,
    pub is_stock_ff_prefix: bool,
    pub tag_ascii: String,
    pub s1_off: u32,
    pub s1_len: u32,
    pub s1_dst: u32,
    pub s2_off: u32,
    pub s2_len: u32,
    pub s2_dst: u32,
    pub segments_in_bounds: bool,
    pub initial_sp: Option<u32>,
    pub reset_vector: Option<u32>,
    pub active_irq_handlers: usize,
}

#[derive(Debug, Clone)]
pub struct RegionDiagnostic {
    pub index: usize,
    pub kind: u8,
    pub load_addr: u32,
    pub payload_len: u32,
    pub crc_ok: bool,
    pub expected_partition: &'static str,
    pub stream_wire_len: usize,
    pub nibble_chunks: usize,
    pub note: String,
}

#[derive(Debug, Clone)]
pub struct FirmwarePreflightReport {
    pub verdict: FlashSafetyVerdict,
    pub hardware_flash_allowed: bool,
    pub virtual_flash_allowed: bool,
    pub app_header: Option<AppHeaderInfo>,
    pub blocking_reasons: Vec<String>,
    pub warnings: Vec<String>,
    pub region_diagnostics: Vec<RegionDiagnostic>,
    pub total_wire_frames: usize,
}

pub fn stock_partition_info(kind: u8) -> (Option<u32>, &'static str) {
    match kind {
        0x62 => (Some(0x0003_8000), "Main ARM Cortex-M7F App (ITCM + SDRAM)"),
        0x63 => (Some(0x0074_0000), "NAM / Amp Model Bank"),
        0x64 => (Some(0x0080_0000), "Effects / DSP / UI Data (flash 0x60800000)"),
        0x65 => (Some(0x009C_0000), "Cabinet IR Bank"),
        0x66 => (Some(0x00A8_0000), "Factory Preset Bank"),
        0x67 => (Some(0x0000_0000), "Co-processor / Secondary Image A"),
        0x68 => (Some(0x0000_0000), "Co-processor / Table Blob B"),
        0x6F => (None, "OpenGP150 Metadata / Manifest (non-colliding)"),
        _ => (None, "Unknown HTFW Region Kind"),
    }
}

pub fn parse_app_header(data: &[u8]) -> Option<AppHeaderInfo> {
    if data.len() < 0x28 {
        return None;
    }
    let is_custom_ogpf = &data[0..4] == b"OGPF";
    let is_stock_ff_prefix = data[0..8].iter().all(|&b| b == 0xFF);
    let tag_bytes: Vec<u8> = data[8..16]
        .iter()
        .copied()
        .take_while(|&b| (0x20..=0x7E).contains(&b))
        .collect();
    let tag_ascii = String::from_utf8_lossy(&tag_bytes).to_string();

    let s1_off = u32::from_le_bytes(data[0x10..0x14].try_into().unwrap());
    let s1_len = u32::from_le_bytes(data[0x14..0x18].try_into().unwrap());
    let s1_dst = u32::from_le_bytes(data[0x18..0x1C].try_into().unwrap());
    let s2_off = u32::from_le_bytes(data[0x1C..0x20].try_into().unwrap());
    let s2_len = u32::from_le_bytes(data[0x20..0x24].try_into().unwrap());
    let s2_dst = u32::from_le_bytes(data[0x24..0x28].try_into().unwrap());

    let s1_rel = s1_off.checked_sub(0x0003_8000);
    let s2_rel = s2_off.checked_sub(0x0003_8000);
    let segments_in_bounds = match (s1_rel, s2_rel) {
        (Some(r1), Some(r2)) => {
            let e1 = (r1 as usize).checked_add(s1_len as usize);
            let e2 = (r2 as usize).checked_add(s2_len as usize);
            matches!((e1, e2), (Some(a), Some(b)) if a <= data.len() && b <= data.len())
        }
        _ => false,
    };

    let (initial_sp, reset_vector, active_irq_handlers) = if segments_in_bounds {
        let start = s1_rel.unwrap() as usize;
        let itcm = &data[start..start + s1_len as usize];
        let sp = (itcm.len() >= 4).then(|| u32::from_le_bytes(itcm[0..4].try_into().unwrap()));
        let rv = (itcm.len() >= 8).then(|| u32::from_le_bytes(itcm[4..8].try_into().unwrap()));
        // Scan up to 176 vectors (16 system + 160 i.MX RT106x NVIC IRQs = 704 bytes)
        let vec_bytes = itcm.len().min(704) & !3;
        let mut active = 0usize;
        if vec_bytes > 8 {
            for slot in (8..vec_bytes).step_by(4) {
                let addr = u32::from_le_bytes(itcm[slot..slot + 4].try_into().unwrap());
                if addr != 0 && (addr & 1) == 1 && addr < 0x1000_0000 {
                    active += 1;
                }
            }
        }
        (sp, rv, active)
    } else {
        (None, None, 0)
    };

    Some(AppHeaderInfo {
        is_custom_ogpf,
        is_stock_ff_prefix,
        tag_ascii,
        s1_off,
        s1_len,
        s1_dst,
        s2_off,
        s2_len,
        s2_dst,
        segments_in_bounds,
        initial_sp,
        reset_vector,
        active_irq_handlers,
    })
}

#[derive(Debug, Clone)]
pub struct FirmwareRegion {
    pub index: usize,
    pub crc16_expected: u16,
    pub crc16_actual: u16,
    pub crc_ok: bool,
    pub pad: u8,
    pub kind: u8,
    pub load_addr: u32,
    pub stream_off: u32,
    pub payload_len: u32,
    pub data: Vec<u8>,
}

/// Formats 3-byte `[major, minor, patch]` HTFW/CustomFwInfo versions.
/// Maps `[0, 1, 0]` (current `FW_VERSION`) to `"0.1.0"` and legacy `[0, 3, 1..=26]` to `"0.3.a".."0.3.z"`.
pub fn format_fw_version(v: [u8; 3]) -> String {
    if v[0] == 0 && v[1] == 3 && (1..=26).contains(&v[2]) {
        let letter = (b'a' + v[2] - 1) as char;
        format!("0.3.{letter}")
    } else {
        format!("{}.{}.{}", v[0], v[1], v[2])
    }
}

/// Formats a `CustomFwInfo` 3-byte version for host UI / CLI display, suffixing `-alpha` for current `FW_VERSION`.
pub fn format_fw_display(v: [u8; 3]) -> String {
    if v == opengp150_core::FW_VERSION {
        opengp150_core::FW_VERSION_STR.to_string()
    } else {
        format_fw_version(v)
    }
}

/// Formats a `CustomFwInfo` reply preferring the device-reported full SemVer string (e.g. `"0.4.0-alpha"`)
/// and falling back to `format_fw_display(info.version)` on legacy 44-byte replies.
pub fn format_custom_fw_version(info: &opengp150_core::CustomFwInfo) -> String {
    if let Some(s) = info.version_str_opt() {
        s.to_string()
    } else {
        format_fw_display(info.version)
    }
}

#[derive(Debug, Clone)]
pub struct FirmwarePackage {
    pub device_name: String,
    pub version: String,
    pub format_version: u16,
    pub declared_file_size: u32,
    pub actual_file_size: usize,
    pub header_crc_expected: u16,
    pub header_crc_actual: u16,
    pub header_crc_ok: bool,
    pub decompressed_size: u32,
    pub regions: Vec<FirmwareRegion>,
    pub build_identity: Option<opengp150_core::FwBuildIdentity>,
}

impl FirmwarePackage {
    pub fn parse(data: &[u8]) -> Result<Self, String> {
        if data.len() < 0x38 {
            return Err("file smaller than 56-byte HTFW header".to_string());
        }
        if &data[0..4] != b"HTFW" {
            return Err("missing HTFW magic".to_string());
        }

        let header_crc_expected = u16::from_be_bytes([data[4], data[5]]);
        let header_crc_actual = crc16_modbus(&data[6..]);
        let header_crc_ok = header_crc_expected == header_crc_actual;

        let format_version = u16::from_le_bytes([data[6], data[7]]);
        let declared_file_size = u32::from_le_bytes(data[8..12].try_into().unwrap());

        let name_slice = &data[12..28];
        let nul = name_slice.iter().position(|&b| b == 0).unwrap_or(16);
        let device_name = String::from_utf8_lossy(&name_slice[..nul]).to_string();

        let version = if data[28] == b'V' {
            format!("V{}", format_fw_version([data[29], data[30], data[31]]))
        } else {
            format!(
                "{}.{}.{}.{}",
                data[28], data[29], data[30], data[31]
            )
        };

        let compressed_flag = data[0x21];
        let region_count = data[0x22] as usize;
        let extra_hdr = data[0x23] as usize;
        let decompressed_size = u32::from_le_bytes(data[0x24..0x28].try_into().unwrap());

        let dir_base = 0x38usize.saturating_add(extra_hdr);
        let dir_end = dir_base + region_count * 16;
        let raw = match compressed_flag {
            1 => {
                if data.len() < dir_end + 4 {
                    return Err("truncated HTFW region directory".to_string());
                }
                let stream_decl_len =
                    u32::from_le_bytes(data[dir_end..dir_end + 4].try_into().unwrap());
                let expected = (stream_decl_len as usize).max(decompressed_size as usize);
                lzo1x_decompress(&data[dir_end + 4..], Some(expected))?
            }
            0 => {
                if data.len() < dir_end {
                    return Err("truncated HTFW region directory".to_string());
                }
                data[dir_end..].to_vec()
            }
            other => {
                return Err(format!("unsupported HTFW compression flag: 0x{other:02x}"));
            }
        };

        let mut regions = Vec::with_capacity(region_count);
        for i in 0..region_count {
            let off = dir_base + i * 16;
            let crc16_expected = u16::from_be_bytes([data[off], data[off + 1]]);
            let pad = data[off + 2];
            let kind = data[off + 3];
            let load_addr = u32::from_le_bytes(data[off + 4..off + 8].try_into().unwrap());
            let stream_off = u32::from_le_bytes(data[off + 8..off + 12].try_into().unwrap());
            let payload_len = u32::from_le_bytes(data[off + 12..off + 16].try_into().unwrap());

            let start = stream_off as usize;
            let end = start.saturating_add(payload_len as usize);
            if end > raw.len() {
                return Err(format!(
                    "region {i} out of bounds: {start}..{end} > {}",
                    raw.len()
                ));
            }
            let slice = raw[start..end].to_vec();
            let crc16_actual = crc16_modbus(&slice);

            regions.push(FirmwareRegion {
                index: i,
                crc16_expected,
                crc16_actual,
                crc_ok: crc16_expected == crc16_actual,
                pad,
                kind,
                load_addr,
                stream_off,
                payload_len,
                data: slice,
            });
        }

        let build_identity = regions
            .iter()
            .find(|r| r.kind == 0x62)
            .and_then(|r| opengp150_core::FwBuildIdentity::scan_in_bytes(&r.data));

        Ok(Self {
            device_name,
            version,
            format_version,
            declared_file_size,
            actual_file_size: data.len(),
            header_crc_expected,
            header_crc_actual,
            header_crc_ok,
            decompressed_size,
            regions,
            build_identity,
        })
    }

    pub fn load_file(path: &Path) -> Result<Self, String> {
        let bytes = fs::read(path).map_err(|e| format!("failed to read {}: {e}", path.display()))?;
        Self::parse(&bytes)
    }

    pub fn unpack_regions(&self, out_dir: &Path) -> Result<usize, String> {
        fs::create_dir_all(out_dir)
            .map_err(|e| format!("failed to create {}: {e}", out_dir.display()))?;
        for r in &self.regions {
            let fname = format!(
                "region_{:02}_kind_0x{:02x}_load_0x{:08x}.bin",
                r.index, r.kind, r.load_addr
            );
            fs::write(out_dir.join(fname), &r.data)
                .map_err(|e| format!("failed to write region {}: {e}", r.index))?;
        }
        Ok(self.regions.len())
    }

    /// Runs integrity, partition-map, and bare-metal readiness preflight checks before flashing.
    pub fn preflight(&self) -> FirmwarePreflightReport {
        let mut blocking_reasons = Vec::new();
        let mut warnings = Vec::new();
        let mut region_diagnostics = Vec::with_capacity(self.regions.len());

        let mut all_crcs_ok = self.header_crc_ok;
        if !self.header_crc_ok {
            blocking_reasons.push(format!(
                "HTFW header CRC-16/MODBUS mismatch (expected 0x{:04x}, actual 0x{:04x}).",
                self.header_crc_expected, self.header_crc_actual
            ));
        }

        // Start + final 0x11 0x6E 0x6E frame
        let mut total_wire_frames = 2usize;
        let mut app_header = None;
        let mut has_stock_app_0x62 = false;
        let mut itcm_too_large = false;
        let mut has_manifest_collision_0x64 = false;

        for r in &self.regions {
            if !r.crc_ok {
                all_crcs_ok = false;
                blocking_reasons.push(format!(
                    "Region #{} (kind=0x{:02x}) CRC-16/MODBUS mismatch.",
                    r.index, r.kind
                ));
            }
            let (expected_addr, expected_partition) = stock_partition_info(r.kind);
            let stream_wire_len = 2 + r.data.len();
            let nibble_chunks = stream_wire_len.div_ceil(HTFW_NIBBLE_CHUNK);
            total_wire_frames += 2 + nibble_chunks; // 0x11 0x61 + chunks + 0x11 0x6E

            let mut note = String::new();
            if let Some(exp) = expected_addr
                && r.load_addr != exp
            {
                note = format!("expected load_addr 0x{exp:08x}, got 0x{:08x}", r.load_addr);
                warnings.push(format!("Region #{} (kind=0x{:02x}): {note}", r.index, r.kind));
            }

            if r.kind == 0x62 {
                if let Some(info) = parse_app_header(&r.data) {
                    if !info.segments_in_bounds {
                        blocking_reasons.push(
                            "Region 0x62 dual-segment header offsets exceed payload bounds."
                                .to_string(),
                        );
                    }
                    if info.is_custom_ogpf {
                        warnings.push(
                            "Region 0x62 uses custom 'OGPF' header prefix instead of stock 0xFF*8."
                                .to_string(),
                        );
                    }
                    const MAX_ITCM_BYTES: u32 = 224 * 1024;
                    if info.s1_len > MAX_ITCM_BYTES {
                        itcm_too_large = true;
                        blocking_reasons.push(format!(
                            "Region 0x62 ITCM segment ({} B) exceeds the 224 KiB ({} B) GP-150 hardware FlexRAM ITCM limit.",
                            info.s1_len, MAX_ITCM_BYTES
                        ));
                    }
                    has_stock_app_0x62 = r.load_addr == 0x0003_8000 && info.segments_in_bounds;
                    app_header = Some(info);
                } else {
                    blocking_reasons
                        .push("Region 0x62 missing valid 0x28-byte application header.".to_string());
                }
            }

            if r.kind == 0x64 && (r.data.starts_with(b"{") || r.data.len() < 4096) {
                has_manifest_collision_0x64 = true;
                note = "COLLISION: small/JSON payload targets stock FX/DSP/UI flash 0x60800000"
                    .to_string();
                blocking_reasons.push(
                    "Region 0x64 (0x00800000) would overwrite the stock 1.24 MB FX/DSP/UI partition."
                        .to_string(),
                );
            }

            if note.is_empty() {
                note = if r.crc_ok { "OK".into() } else { "CRC BAD".into() };
            }

            region_diagnostics.push(RegionDiagnostic {
                index: r.index,
                kind: r.kind,
                load_addr: r.load_addr,
                payload_len: r.payload_len,
                crc_ok: r.crc_ok,
                expected_partition,
                stream_wire_len,
                nibble_chunks,
                note,
            });
        }

        let is_non_gp150_name = self.device_name != "GP-150";
        let is_experimental_hdr = app_header
            .as_ref()
            .is_some_and(|h| h.is_custom_ogpf || !h.is_stock_ff_prefix);
        let has_incomplete_vectors = app_header
            .as_ref()
            .is_some_and(|h| h.initial_sp.is_none() || h.reset_vector.is_none() || h.active_irq_handlers < 5);
        let has_manifest_0x6f = self.regions.iter().any(|r| r.kind == 0x6F);
        let looks_incomplete_layout =
            !has_stock_app_0x62 || (!has_manifest_0x6f && self.regions.len() < 5);

        if is_non_gp150_name {
            blocking_reasons.push(format!(
                "HTFW device_name '{}' does not match 'GP-150' expected by factory bootloader / 5868USB.",
                self.device_name
            ));
        }
        if is_experimental_hdr {
            blocking_reasons.push(
                "Region 0x62 does not carry the stock 0xFF*8 CRT0 header prefix."
                    .to_string(),
            );
        }
        if has_incomplete_vectors {
            blocking_reasons.push(
                "Region 0x62 ITCM image lacks a complete Cortex-M7F vector table (SP, reset vector, and NVIC IRQ handlers)."
                    .to_string(),
            );
        } else if has_manifest_0x6f && all_crcs_ok && !has_manifest_collision_0x64 {
            warnings.push(
                "Custom OpenGP150-FW package (0x62 app + 0x6F manifest): leaves stock bootloader (0x000000..0x038000) and stock FX/IR/preset partitions intact."
                    .to_string(),
            );
        } else if self.regions.len() == 1 && has_stock_app_0x62 && all_crcs_ok {
            warnings.push(
                "Single-region OpenGP150-FW package (0x62 app @ 0x00038000): leaves stock bootloader (0x000000..0x038000) and stock FX/IR/preset partitions intact."
                    .to_string(),
            );
        } else if looks_incomplete_layout && all_crcs_ok && !has_manifest_collision_0x64 {
            warnings.push(
                "Package contains fewer than the 5 core stock partitions (0x62..0x66); partial flash may leave banks mismatched."
                    .to_string(),
            );
        }

        let verdict = if !all_crcs_ok {
            FlashSafetyVerdict::BlockedInvalidIntegrity
        } else if is_non_gp150_name
            || is_experimental_hdr
            || has_incomplete_vectors
            || itcm_too_large
            || has_manifest_collision_0x64
            || !has_stock_app_0x62
        {
            FlashSafetyVerdict::BlockedExperimentalFirmware
        } else {
            FlashSafetyVerdict::SafeForStockHardware
        };

        let hardware_flash_allowed = verdict == FlashSafetyVerdict::SafeForStockHardware;
        let virtual_flash_allowed = all_crcs_ok;

        FirmwarePreflightReport {
            verdict,
            hardware_flash_allowed,
            virtual_flash_allowed,
            app_header,
            blocking_reasons,
            warnings,
            region_diagnostics,
            total_wire_frames,
        }
    }

    /// Packs clean-room bare-metal ARM Cortex-M7F ELF segments + open descriptor into an HTFW `.bin`.
    pub fn build_from_arm_elf(
        elf: &[u8],
        device_name: &str,
        version: [u8; 3],
    ) -> Result<Vec<u8>, String> {
        let (itcm, mut xip) = extract_itcm_xip_from_elf32(elf)?;
        if itcm.is_empty() || xip.is_empty() {
            return Err("ELF must contain both ITCM (0x00000000) and XIP (0x80000000) segments".into());
        }
        // Keep SDRAM image 4-byte aligned with 2+ trailing pad bytes like stock region_00.
        while (xip.len() & 3) != 0 {
            xip.push(0);
        }

        let mut region0 = Vec::with_capacity(0x28 + itcm.len() + xip.len() + 2);
        region0.resize(0x28, 0);
        region0[0..8].fill(0xFF);
        let patch_tag = if version[0] == 0 && version[1] == 3 && (1..=26).contains(&version[2]) {
            b'a' + version[2] - 1
        } else {
            b'0' + (version[2] % 10)
        };
        region0[8..12].copy_from_slice(&[
            b'V',
            b'0' + (version[0] % 10),
            b'0' + (version[1] % 10),
            patch_tag,
        ]);
        let itcm_load = 0x0003_8028u32;
        let xip_off = itcm_load + itcm.len() as u32;
        region0[0x10..0x14].copy_from_slice(&itcm_load.to_le_bytes());
        region0[0x14..0x18].copy_from_slice(&(itcm.len() as u32).to_le_bytes());
        region0[0x18..0x1C].copy_from_slice(&0x0000_0000u32.to_le_bytes());
        region0[0x1c..0x20].copy_from_slice(&xip_off.to_le_bytes());
        region0[0x20..0x24].copy_from_slice(&(xip.len() as u32).to_le_bytes());
        region0[0x24..0x28].copy_from_slice(&0x8000_0000u32.to_le_bytes());
        region0.extend_from_slice(&itcm);
        region0.extend_from_slice(&xip);
        region0.extend_from_slice(&[0u8; 2]);

        // Emit only stock-compatible region 0x62 @ 0x0003_8000 so Stock GP-150 Suite / GP-150
        // bootloader never receives an unknown region kind or a 0x0000_0000 load address.
        Self::pack_htfw(device_name, version, &[(0x62, 0x0003_8000, region0.as_slice())])
    }

    /// Packages arbitrary `(kind, load_addr, data)` regions into a CRC-signed `HTFW` v1 `.bin`.
    pub fn pack_htfw(
        device_name: &str,
        version: [u8; 3],
        regions: &[(u8, u32, &[u8])],
    ) -> Result<Vec<u8>, String> {
        if regions.is_empty() || regions.len() > 8 {
            return Err("HTFW region count must be 1..=8".to_string());
        }

        let mut raw = Vec::new();
        let mut dir_entries = Vec::with_capacity(regions.len() * 16);
        for &(kind, load_addr, payload) in regions {
            let off = raw.len() as u32;
            let len = payload.len() as u32;
            let crc = crc16_modbus(payload);
            raw.extend_from_slice(payload);

            let mut entry = [0u8; 16];
            entry[0..2].copy_from_slice(&crc.to_be_bytes());
            entry[2] = 0;
            entry[3] = kind;
            entry[4..8].copy_from_slice(&load_addr.to_le_bytes());
            entry[8..12].copy_from_slice(&off.to_le_bytes());
            entry[12..16].copy_from_slice(&len.to_le_bytes());
            dir_entries.extend_from_slice(&entry);
        }

        let compressed = lzo1x_compress(&raw);
        let dir_end = 0x38 + regions.len() * 16;
        let total_size = dir_end + 4 + compressed.len();

        let mut out = vec![0u8; total_size];
        out[0..4].copy_from_slice(b"HTFW");
        out[6..8].copy_from_slice(&1u16.to_le_bytes()); // format_version = 1
        out[8..12].copy_from_slice(&(total_size as u32).to_le_bytes());

        let nb = device_name.as_bytes();
        let nlen = nb.len().min(16);
        out[12..12 + nlen].copy_from_slice(&nb[..nlen]);
        out[28] = b'V';
        out[29] = version[0];
        out[30] = version[1];
        out[31] = version[2];
        out[0x20] = 0x03; // Stock GP-150 HTFW hardware/package flag
        out[0x21] = 0x01; // LZO1X-compressed stream (required by Stock GP-150 Suite _parseHTFWFormat)
        out[0x22] = regions.len() as u8;
        out[0x23] = 0x00; // extra_hdr_len
        out[0x24..0x28].copy_from_slice(&(raw.len() as u32).to_le_bytes());
        out[0x38..dir_end].copy_from_slice(&dir_entries);
        out[dir_end..dir_end + 4].copy_from_slice(&(raw.len() as u32).to_le_bytes());
        out[dir_end + 4..].copy_from_slice(&compressed);

        let hcrc = crc16_modbus(&out[6..]);
        out[4..6].copy_from_slice(&hcrc.to_be_bytes());
        Ok(out)
    }
}

fn extract_itcm_xip_from_elf32(elf: &[u8]) -> Result<(Vec<u8>, Vec<u8>), String> {
    if elf.len() < 52 || &elf[0..4] != b"\x7fELF" || elf[4] != 1 || elf[5] != 1 {
        return Err("expected little-endian ELF32 executable".to_string());
    }
    let e_machine = u16::from_le_bytes([elf[18], elf[19]]);
    if e_machine != 40 {
        return Err(format!("expected ARM ELF (e_machine=40), got {e_machine}"));
    }
    let e_phoff = u32::from_le_bytes(elf[28..32].try_into().unwrap()) as usize;
    let e_phentsize = u16::from_le_bytes([elf[42], elf[43]]) as usize;
    let e_phnum = u16::from_le_bytes([elf[44], elf[45]]) as usize;

    let mut itcm = Vec::new();
    let mut xip = Vec::new();
    for i in 0..e_phnum {
        let off = e_phoff + i * e_phentsize;
        if off + 32 > elf.len() {
            return Err("truncated ELF program header".to_string());
        }
        let p_type = u32::from_le_bytes(elf[off..off + 4].try_into().unwrap());
        let p_offset = u32::from_le_bytes(elf[off + 4..off + 8].try_into().unwrap()) as usize;
        let p_paddr = u32::from_le_bytes(elf[off + 12..off + 16].try_into().unwrap()) as usize;
        let p_filesz = u32::from_le_bytes(elf[off + 16..off + 20].try_into().unwrap()) as usize;
        if p_type != 1 || p_filesz == 0 {
            continue;
        }
        let seg = elf
            .get(p_offset..p_offset + p_filesz)
            .ok_or_else(|| "ELF segment out of file bounds".to_string())?;

        if p_paddr < 0x1000_0000 {
            if itcm.len() < p_paddr + p_filesz {
                itcm.resize(p_paddr + p_filesz, 0);
            }
            itcm[p_paddr..p_paddr + p_filesz].copy_from_slice(seg);
        } else if p_paddr >= 0x8000_0000 {
            let rel = p_paddr - 0x8000_0000;
            if xip.len() < rel + p_filesz {
                xip.resize(rel + p_filesz, 0);
            }
            xip[rel..rel + p_filesz].copy_from_slice(seg);
        }
    }
    Ok((itcm, xip))
}
