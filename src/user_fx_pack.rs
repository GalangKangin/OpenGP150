// SPDX-License-Identifier: GPL-3.0-only
// OpenGP150 — Pure-Rust ARM32 ELF -> `.ogfx` custom effect packager, inspector & re-classifier.

use opengp150_core::{
    OGFX_ABI_VERSION, OGFX_FLAG_NATIVE_ARM, OGFX_FLAG_STEREO, USER_FX_HEADER_LEN,
    USER_FX_MAX_CODE_LEN, USER_FX_MAX_PARAMS, USER_FX_MAX_STATE_BYTES, UserFxHeader,
    UserFxParamDesc, crc32_ieee, user_fx_cat_normalize, user_fx_cat_short_name,
};

const ELF_MAGIC: [u8; 4] = [0x7F, b'E', b'L', b'F'];
const ELFCLASS32: u8 = 1;
const ELFDATA2LSB: u8 = 1;
const EM_ARM: u16 = 40;
const SHT_PROGBITS: u32 = 1;
const SHT_SYMTAB: u32 = 2;
const SHT_NOBITS: u32 = 8;
const SHT_REL: u32 = 9;
const SHF_ALLOC: u32 = 0x2;
const SHF_WRITE: u32 = 0x1;

fn u16_le(b: &[u8], off: usize) -> Result<u16, String> {
    if off + 2 > b.len() {
        return Err("ELF truncated reading u16".to_string());
    }
    Ok(u16::from_le_bytes([b[off], b[off + 1]]))
}

fn u32_le(b: &[u8], off: usize) -> Result<u32, String> {
    if off + 4 > b.len() {
        return Err("ELF truncated reading u32".to_string());
    }
    Ok(u32::from_le_bytes([b[off], b[off + 1], b[off + 2], b[off + 3]]))
}

/// Parses a CLI parameter descriptor string of the form `Name:min:max:default` (or `Name`).
pub fn parse_param_spec(spec: &str) -> Result<UserFxParamDesc, String> {
    let parts: Vec<&str> = spec.split(':').collect();
    if parts.is_empty() || parts[0].trim().is_empty() {
        return Err(format!("Invalid --param spec '{spec}' (expected Name:min:max:default)"));
    }
    let name = parts[0].trim();
    if parts.len() == 1 {
        return Ok(UserFxParamDesc::from_parts(name, 0.0, 100.0, 50.0));
    }
    if parts.len() != 4 {
        return Err(format!("Invalid --param spec '{spec}' (expected Name:min:max:default)"));
    }
    let min: f32 = parts[1].trim().parse().map_err(|_| format!("Bad min in '{spec}'"))?;
    let max: f32 = parts[2].trim().parse().map_err(|_| format!("Bad max in '{spec}'"))?;
    let def: f32 = parts[3].trim().parse().map_err(|_| format!("Bad default in '{spec}'"))?;
    if !min.is_finite() || !max.is_finite() || !def.is_finite() || max < min {
        return Err(format!("Invalid parameter range in '{spec}'"));
    }
    Ok(UserFxParamDesc::from_parts(name, min, max, def))
}

#[derive(Clone, Debug)]
struct ElfSec {
    name: String,
    sh_type: u32,
    sh_flags: u32,
    sh_addr: u32,
    sh_offset: u32,
    sh_size: u32,
    sh_link: u32,
    sh_entsize: u32,
}

/// Options controlling `.ogfx` packaging from a compiled Cortex-M7F Thumb-2 PIC ELF.
#[derive(Clone, Debug)]
pub struct PackFxOptions {
    pub name: String,
    pub author: String,
    pub category: u8,
    pub state_bytes: u32,
    pub stereo: bool,
    pub params: Vec<UserFxParamDesc>,
}

/// Packs a compiled ARM32 little-endian PIC ELF (linked with `sdk/opengp150_fx.ld`) into a
/// CRC-protected `.ogfx` binary ready for upload to OpenGP150 hardware or Virtual engine.
pub fn pack_elf_to_ogfx(elf: &[u8], opts: &PackFxOptions) -> Result<Vec<u8>, String> {
    if elf.len() < 52 || elf[0..4] != ELF_MAGIC {
        return Err("Not a valid ELF binary".to_string());
    }
    if elf[4] != ELFCLASS32 || elf[5] != ELFDATA2LSB {
        return Err("Expected 32-bit little-endian ELF (thumbv7em-none-eabihf)".to_string());
    }
    let e_machine = u16_le(elf, 18)?;
    if e_machine != EM_ARM {
        return Err(format!("Expected EM_ARM (40) ELF, got machine={e_machine}"));
    }
    let e_shoff = u32_le(elf, 32)? as usize;
    let e_shentsize = u16_le(elf, 46)? as usize;
    let e_shnum = u16_le(elf, 48)? as usize;
    let e_shstrndx = u16_le(elf, 50)? as usize;
    if e_shoff == 0 || e_shnum == 0 || e_shstrndx >= e_shnum {
        return Err("ELF is missing section headers".to_string());
    }
    let shstr_hdr = e_shoff + e_shstrndx * e_shentsize;
    let shstr_off = u32_le(elf, shstr_hdr + 16)? as usize;
    let shstr_sz = u32_le(elf, shstr_hdr + 20)? as usize;
    if shstr_off + shstr_sz > elf.len() {
        return Err("ELF shstrtab out of bounds".to_string());
    }

    let mut sections = Vec::with_capacity(e_shnum);
    for i in 0..e_shnum {
        let base = e_shoff + i * e_shentsize;
        let sh_name = u32_le(elf, base)? as usize;
        let sh_type = u32_le(elf, base + 4)?;
        let sh_flags = u32_le(elf, base + 8)?;
        let sh_addr = u32_le(elf, base + 12)?;
        let sh_offset = u32_le(elf, base + 16)?;
        let sh_size = u32_le(elf, base + 20)?;
        let sh_link = u32_le(elf, base + 24)?;
        let sh_entsize = u32_le(elf, base + 36)?;
        let name_start = shstr_off + sh_name;
        let name_end = elf[name_start..shstr_off + shstr_sz]
            .iter()
            .position(|&b| b == 0)
            .map(|p| name_start + p)
            .unwrap_or(shstr_off + shstr_sz);
        let name = core::str::from_utf8(&elf[name_start..name_end])
            .unwrap_or("")
            .to_string();
        sections.push(ElfSec {
            name,
            sh_type,
            sh_flags,
            sh_addr,
            sh_offset,
            sh_size,
            sh_link,
            sh_entsize,
        });
    }

    // Reject mutable globals (.data/.bss) and GOT tables so plugins stay strictly position-independent.
    let mut min_addr: Option<u32> = None;
    let mut max_end: u32 = 0;
    let mut load_secs = Vec::new();
    for s in &sections {
        if (s.sh_flags & SHF_ALLOC) != 0 && s.sh_size > 0 {
            if s.name.starts_with(".got") {
                return Err(format!(
                    "Unsupported GOT section '{}' ({} B): compile with -fPIC and avoid global pointers/vtables",
                    s.name, s.sh_size
                ));
            }
            if (s.sh_flags & SHF_WRITE) != 0 || s.sh_type == SHT_NOBITS {
                return Err(format!(
                    "Mutable global section '{}' ({} B) is forbidden in .ogfx plugins; store state inside `void* state`",
                    s.name, s.sh_size
                ));
            }
            if s.sh_type == SHT_PROGBITS {
                min_addr = Some(min_addr.map_or(s.sh_addr, |m| m.min(s.sh_addr)));
                max_end = max_end.max(s.sh_addr.saturating_add(s.sh_size));
                load_secs.push(s);
            }
        }
        // Check emitted static relocations for absolute/GOT relocs that cannot run from arbitrary SDRAM address.
        if s.sh_type == SHT_REL && s.sh_entsize >= 8 {
            let off = s.sh_offset as usize;
            let sz = s.sh_size as usize;
            let es = s.sh_entsize as usize;
            let mut p = off;
            while p + 8 <= off + sz && p + 8 <= elf.len() {
                let r_info = u32_le(elf, p + 4)?;
                let r_type = r_info & 0xFF;
                // Allow PC-relative Thumb/ARM branches & pools only (reject R_ARM_ABS32=2, R_ARM_GOT_BREL=26, etc.).
                // Common PC-rel: R_ARM_NONE(0), PC24(1), REL32(3), THM_CALL(10), THM_JUMP24(30), THM_JUMP11(102), THM_JUMP8(103), MOVW_PREL_NC(45), MOVT_PREL(46), THM_MOVW_PREL_NC(49), THM_MOVT_PREL(50).
                if matches!(r_type, 2 | 25 | 26 | 43 | 44 | 47 | 48) {
                    return Err(format!(
                        "Unsupported non-PIC ARM relocation type {r_type} in '{}'; avoid function pointers/global tables and compile with -fPIC",
                        s.name
                    ));
                }
                p += es;
            }
        }
    }

    let base_addr = min_addr.ok_or("ELF has no allocatable .text/.rodata sections")?;
    let total_code_len = (max_end - base_addr) as usize;
    if total_code_len == 0 || total_code_len > USER_FX_MAX_CODE_LEN {
        return Err(format!(
            "Code+rodata size {total_code_len} B exceeds limit (1..={USER_FX_MAX_CODE_LEN} B)"
        ));
    }

    let mut code = vec![0u8; total_code_len];
    for s in load_secs {
        let src_start = s.sh_offset as usize;
        let src_end = src_start + s.sh_size as usize;
        if src_end > elf.len() {
            return Err(format!("Section '{}' extends past end of ELF", s.name));
        }
        let dst_start = (s.sh_addr - base_addr) as usize;
        let dst_end = dst_start + s.sh_size as usize;
        code[dst_start..dst_end].copy_from_slice(&elf[src_start..src_end]);
    }

    // Resolve entry symbols from SHT_SYMTAB.
    let mut init_off = u32::MAX;
    let mut reset_off = u32::MAX;
    let mut process_off: Option<u32> = None;
    for s in &sections {
        if s.sh_type != SHT_SYMTAB || s.sh_entsize < 16 {
            continue;
        }
        let str_sec = sections
            .get(s.sh_link as usize)
            .ok_or("ELF symtab references invalid strtab")?;
        let str_base = str_sec.sh_offset as usize;
        let str_end = str_base + str_sec.sh_size as usize;
        let mut p = s.sh_offset as usize;
        let sym_end = p + s.sh_size as usize;
        while p + 16 <= sym_end && p + 16 <= elf.len() {
            let st_name = u32_le(elf, p)? as usize;
            let st_value = u32_le(elf, p + 4)?;
            let ns = str_base + st_name;
            if ns < str_end && str_end <= elf.len() {
                let ne = elf[ns..str_end]
                    .iter()
                    .position(|&b| b == 0)
                    .map(|q| ns + q)
                    .unwrap_or(str_end);
                let sym = core::str::from_utf8(&elf[ns..ne]).unwrap_or("");
                let raw_addr = st_value & !1u32;
                if raw_addr >= base_addr && raw_addr < max_end {
                    let rel = raw_addr - base_addr;
                    match sym {
                        "ogfx_init" => init_off = rel,
                        "ogfx_reset" => reset_off = rel,
                        "ogfx_process" => process_off = Some(rel),
                        _ => {}
                    }
                }
            }
            p += s.sh_entsize as usize;
        }
    }
    let process_off = process_off
        .ok_or("Required symbol `ogfx_process` not found in ELF symbol table")?;

    if opts.state_bytes as usize > USER_FX_MAX_STATE_BYTES {
        return Err(format!(
            "state_bytes {} exceeds limit ({USER_FX_MAX_STATE_BYTES})",
            opts.state_bytes
        ));
    }

    let mut hdr = UserFxHeader::empty();
    hdr.abi_version = OGFX_ABI_VERSION;
    hdr.category = user_fx_cat_normalize(opts.category);
    hdr.param_count = opts.params.len().min(USER_FX_MAX_PARAMS) as u8;
    hdr.flags = OGFX_FLAG_NATIVE_ARM | if opts.stereo { OGFX_FLAG_STEREO } else { 0 };
    hdr.code_len = total_code_len as u32;
    hdr.init_off = init_off;
    hdr.reset_off = reset_off;
    hdr.process_off = process_off;
    hdr.state_bytes = opts.state_bytes;
    hdr.code_crc32 = crc32_ieee(&code);
    hdr.set_name(&opts.name);
    hdr.set_author(&opts.author);
    for (i, pd) in opts.params.iter().take(USER_FX_MAX_PARAMS).enumerate() {
        hdr.params[i] = *pd;
    }

    let mut hdr_bytes = [0u8; USER_FX_HEADER_LEN];
    hdr.encode(&mut hdr_bytes);

    let mut out = Vec::with_capacity(USER_FX_HEADER_LEN + code.len());
    out.extend_from_slice(&hdr_bytes);
    out.extend_from_slice(&code);
    UserFxHeader::validate_package(&out).map_err(|e| format!("Internal pack validation failed: {e}"))?;
    Ok(out)
}

/// Validates and formats a human-readable summary of a `.ogfx` plugin package.
pub fn inspect_ogfx(bytes: &[u8]) -> Result<String, String> {
    let hdr = UserFxHeader::validate_package(bytes).map_err(|e| e.to_string())?;
    let mut s = format!(
        "OGFX v{} | '{}' by '{}' | Category: {} ({})\n  Flags: stereo={} native_arm={} | Code: {} B | State: {} B | CRC32: 0x{:08X}\n  Offsets: init={} reset={} process=0x{:X}\n",
        hdr.abi_version,
        hdr.name_str(),
        if hdr.author_str().is_empty() { "-" } else { hdr.author_str() },
        user_fx_cat_short_name(hdr.category),
        hdr.category,
        (hdr.flags & OGFX_FLAG_STEREO) != 0,
        (hdr.flags & OGFX_FLAG_NATIVE_ARM) != 0,
        hdr.code_len,
        hdr.state_bytes,
        hdr.code_crc32,
        if hdr.init_off == u32::MAX { "none".to_string() } else { format!("0x{:X}", hdr.init_off) },
        if hdr.reset_off == u32::MAX { "none".to_string() } else { format!("0x{:X}", hdr.reset_off) },
        hdr.process_off,
    );
    for i in 0..(hdr.param_count as usize) {
        let p = &hdr.params[i];
        s.push_str(&format!(
            "  Param {i}: '{}' [{:.2}..{:.2}] default={:.2}\n",
            p.name_str(),
            p.min,
            p.max,
            p.default
        ));
    }
    Ok(s)
}

/// Re-classifies a `.ogfx` byte buffer in-place and updates its header CRC32.
pub fn reclassify_ogfx_bytes(bytes: &mut [u8], new_cat: u8) -> Result<(), String> {
    if !UserFxHeader::reclassify_package(bytes, new_cat) {
        return Err("Invalid OGFX package header".to_string());
    }
    UserFxHeader::validate_package(bytes)
        .map(|_| ())
        .map_err(|e| e.to_string())
}
