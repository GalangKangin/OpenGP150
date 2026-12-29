// SPDX-License-Identifier: GPL-3.0-only
// OpenGP150-Core — User Custom C/C++ Effect Plugin (`.ogfx`) format, ABI, category classifier,
// runtime loader, watchdog guard, and safe deterministic host fallback DSP.

use crate::{MAX_SLOT_PARAMS, crc32_ieee};

/// Total persistent user FX plugin slots (`0..=7`).
pub const USER_FX_SLOTS: usize = 8;
/// Maximum total `.ogfx` package size (256 B header + up to 32,512 B Thumb-2 PIC code/rodata).
pub const USER_FX_MAX_BYTES: usize = 32_768;
/// Fixed header size at byte offset `0..256`.
pub const USER_FX_HEADER_LEN: usize = 256;
/// Maximum code + rodata payload bytes following the header.
pub const USER_FX_MAX_CODE_LEN: usize = USER_FX_MAX_BYTES - USER_FX_HEADER_LEN;
/// Per-slot zero-initialized mutable state buffer passed to `ogfx_init` / `ogfx_process`.
pub const USER_FX_MAX_STATE_BYTES: usize = 32_768;
/// Maximum user-configurable parameters exposed on LCD / Desktop / Android / MIDI.
pub const USER_FX_MAX_PARAMS: usize = 8;

/// 4-byte `.ogfx` magic signature.
pub const OGFX_MAGIC: [u8; 4] = *b"OGFX";
/// Current `.ogfx` C ABI version.
pub const OGFX_ABI_VERSION: u16 = 1;

/// Plugin declares stereo processing (both `left` and `right` channels valid).
pub const OGFX_FLAG_STEREO: u32 = 1 << 0;
/// Plugin payload contains native ARM Cortex-M7F Thumb-2 position-independent code.
pub const OGFX_FLAG_NATIVE_ARM: u32 = 1 << 1;
/// Runtime-only summary bit indicating the slot was auto-bypassed after exceeding the cycle watchdog.
pub const OGFX_STATUS_FLAG_FAULTED: u32 = 1 << 31;

/// Dedicated QSPI NOR flash partition (`0x00FA_C000..0x00FE_C000`, 8 x 32 KiB = 256 KiB).
/// Leaves `80 KiB` free before the 16 MiB end (`0x0100_0000`) and zero overlap with Setlists (`0x00FA_4000..0x00FA_C000`).
pub const FLASH_USER_FX_BASE: u32 = 0x00FA_C000;
pub const FLASH_USER_FX_SLOT_STRIDE: u32 = 0x8000;

/// Returns the QSPI NOR flash base address for User FX slot `0..8`.
#[inline]
pub const fn user_fx_slot_flash_addr(slot: usize) -> Option<u32> {
    if slot < USER_FX_SLOTS {
        Some(FLASH_USER_FX_BASE + (slot as u32) * FLASH_USER_FX_SLOT_STRIDE)
    } else {
        None
    }
}

/// First model-index value inside `0xE4CC_VVVV` reserved for custom user FX slots (`0x0100..=0x0107`).
pub const USER_FX_MODEL_BASE: u32 = 0x0100;

// User-selectable effect classification codes.
pub const USER_FX_CAT_PRE: u8 = 0;
pub const USER_FX_CAT_WAH: u8 = 1;
pub const USER_FX_CAT_DST: u8 = 2;
pub const USER_FX_CAT_AMP: u8 = 4;
pub const USER_FX_CAT_NR: u8 = 5;
pub const USER_FX_CAT_CAB: u8 = 6;
pub const USER_FX_CAT_EQ: u8 = 7;
pub const USER_FX_CAT_MOD: u8 = 8;
pub const USER_FX_CAT_DLY: u8 = 9;
pub const USER_FX_CAT_RVB: u8 = 10;
pub const USER_FX_CAT_VOL: u8 = 11;
pub const USER_FX_CAT_OTHER: u8 = 13;

/// Ordered list of all valid user FX category codes (matches UI dropdowns across platforms).
pub const USER_FX_VALID_CATS: [u8; 12] = [
    USER_FX_CAT_PRE,
    USER_FX_CAT_WAH,
    USER_FX_CAT_DST,
    USER_FX_CAT_AMP,
    USER_FX_CAT_NR,
    USER_FX_CAT_CAB,
    USER_FX_CAT_EQ,
    USER_FX_CAT_MOD,
    USER_FX_CAT_DLY,
    USER_FX_CAT_RVB,
    USER_FX_CAT_VOL,
    USER_FX_CAT_OTHER,
];

/// Normalizes an arbitrary category byte to a valid user FX category (`3` NAM & unknown map to `OTHER`).
#[inline]
pub const fn user_fx_cat_normalize(cat: u8) -> u8 {
    match cat {
        0 | 1 | 2 | 4 | 5 | 6 | 7 | 8 | 9 | 10 | 11 | 13 => cat,
        _ => USER_FX_CAT_OTHER,
    }
}

/// Maps a user FX classification to the signal-chain display/CC category index (`0..=11`; `OTHER -> 0`).
#[inline]
pub const fn user_fx_cat_chain_index(cat: u8) -> usize {
    match cat {
        0 | 1 | 2 | 4 | 5 | 6 | 7 | 8 | 9 | 10 | 11 => cat as usize,
        _ => 0,
    }
}

/// Short human-readable badge label for a user FX category.
#[inline]
pub const fn user_fx_cat_short_name(cat: u8) -> &'static str {
    match user_fx_cat_normalize(cat) {
        USER_FX_CAT_PRE => "PRE",
        USER_FX_CAT_WAH => "WAH",
        USER_FX_CAT_DST => "DST",
        USER_FX_CAT_AMP => "AMP",
        USER_FX_CAT_NR => "NR",
        USER_FX_CAT_CAB => "CAB",
        USER_FX_CAT_EQ => "EQ",
        USER_FX_CAT_MOD => "MOD",
        USER_FX_CAT_DLY => "DLY",
        USER_FX_CAT_RVB => "RVB",
        USER_FX_CAT_VOL => "VOL",
        _ => "OTHR",
    }
}

/// Parses a user-supplied category string (`dst`, `mod`, `dly`, `delay`, `reverb`, `other`, etc.).
pub fn user_fx_cat_from_str(s: &str) -> Option<u8> {
    let t = s.trim();
    if t.eq_ignore_ascii_case("pre") || t.eq_ignore_ascii_case("comp") || t.eq_ignore_ascii_case("dyn") {
        Some(USER_FX_CAT_PRE)
    } else if t.eq_ignore_ascii_case("wah") || t.eq_ignore_ascii_case("filter") {
        Some(USER_FX_CAT_WAH)
    } else if t.eq_ignore_ascii_case("dst") || t.eq_ignore_ascii_case("drive") || t.eq_ignore_ascii_case("od") || t.eq_ignore_ascii_case("fuzz") {
        Some(USER_FX_CAT_DST)
    } else if t.eq_ignore_ascii_case("amp") || t.eq_ignore_ascii_case("preamp") {
        Some(USER_FX_CAT_AMP)
    } else if t.eq_ignore_ascii_case("nr") || t.eq_ignore_ascii_case("gate") {
        Some(USER_FX_CAT_NR)
    } else if t.eq_ignore_ascii_case("cab") || t.eq_ignore_ascii_case("ir") {
        Some(USER_FX_CAT_CAB)
    } else if t.eq_ignore_ascii_case("eq") {
        Some(USER_FX_CAT_EQ)
    } else if t.eq_ignore_ascii_case("mod") || t.eq_ignore_ascii_case("modulation") || t.eq_ignore_ascii_case("chorus") || t.eq_ignore_ascii_case("trem") {
        Some(USER_FX_CAT_MOD)
    } else if t.eq_ignore_ascii_case("dly") || t.eq_ignore_ascii_case("delay") {
        Some(USER_FX_CAT_DLY)
    } else if t.eq_ignore_ascii_case("rvb") || t.eq_ignore_ascii_case("reverb") || t.eq_ignore_ascii_case("rev") {
        Some(USER_FX_CAT_RVB)
    } else if t.eq_ignore_ascii_case("vol") || t.eq_ignore_ascii_case("volume") {
        Some(USER_FX_CAT_VOL)
    } else if t.eq_ignore_ascii_case("other") || t.eq_ignore_ascii_case("othr") || t.eq_ignore_ascii_case("misc") || t.eq_ignore_ascii_case("util") {
        Some(USER_FX_CAT_OTHER)
    } else {
        None
    }
}

/// Encodes a custom user FX plugin slot (`0..8`) and classification into an OpenGP150 `effect_id`.
#[inline]
pub const fn user_fx_effect_id(user_cat: u8, slot: usize) -> u32 {
    let chain_cat = user_fx_cat_chain_index(user_cat) as u32;
    let s = (slot % USER_FX_SLOTS) as u32;
    0xE400_0000 | (chain_cat << 16) | USER_FX_MODEL_BASE | s
}

/// Returns `true` when `effect_id` references one of the 8 user custom C/C++ FX slots.
#[inline]
pub const fn is_user_fx_id(effect_id: u32) -> bool {
    (effect_id & 0xFF00_FF00) == 0xE400_0100 && (effect_id & 0xFF) < USER_FX_SLOTS as u32
}

/// Extracts the User FX slot index (`0..8`) from a valid user FX `effect_id`.
#[inline]
pub const fn user_fx_slot_from_id(effect_id: u32) -> Option<usize> {
    if is_user_fx_id(effect_id) {
        Some((effect_id & 0xFF) as usize)
    } else {
        None
    }
}

/// Single parameter metadata entry inside an `.ogfx` header (`22` bytes on wire).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct UserFxParamDesc {
    pub name: [u8; 10],
    pub min: f32,
    pub max: f32,
    pub default: f32,
}

impl UserFxParamDesc {
    pub const WIRE_LEN: usize = 22;

    pub const fn empty() -> Self {
        Self {
            name: [0; 10],
            min: 0.0,
            max: 100.0,
            default: 50.0,
        }
    }

    pub fn from_parts(name: &str, min: f32, max: f32, default: f32) -> Self {
        let mut out = [0u8; 10];
        let b = name.as_bytes();
        let n = b.len().min(10);
        out[..n].copy_from_slice(&b[..n]);
        let lo = if min.is_finite() { min } else { 0.0 };
        let hi = if max.is_finite() && max >= lo { max } else { lo + 100.0 };
        let def = if default.is_finite() { default.clamp(lo, hi) } else { lo };
        Self { name: out, min: lo, max: hi, default: def }
    }

    pub fn name_str(&self) -> &str {
        let end = self.name.iter().position(|&b| b == 0).unwrap_or(10);
        core::str::from_utf8(&self.name[..end]).unwrap_or("Param")
    }

    pub fn encode(&self, out: &mut [u8]) {
        out[0..10].copy_from_slice(&self.name);
        out[10..14].copy_from_slice(&self.min.to_le_bytes());
        out[14..18].copy_from_slice(&self.max.to_le_bytes());
        out[18..22].copy_from_slice(&self.default.to_le_bytes());
    }

    pub fn decode(bytes: &[u8]) -> Option<Self> {
        if bytes.len() < Self::WIRE_LEN {
            return None;
        }
        let mut name = [0u8; 10];
        name.copy_from_slice(&bytes[0..10]);
        let min = f32::from_le_bytes([bytes[10], bytes[11], bytes[12], bytes[13]]);
        let max = f32::from_le_bytes([bytes[14], bytes[15], bytes[16], bytes[17]]);
        let default = f32::from_le_bytes([bytes[18], bytes[19], bytes[20], bytes[21]]);
        if !min.is_finite() || !max.is_finite() || !default.is_finite() || max < min {
            return None;
        }
        Some(Self { name, min, max, default })
    }
}

/// Fixed 256-byte `.ogfx` binary header layout (`0x00..0x100`).
///
/// Layout:
/// - `0x00..0x04`: `magic = "OGFX"`
/// - `0x04..0x06`: `abi_version` (`u16 LE`, must be `1`)
/// - `0x06`: `category` (`u8`: `0=PRE,1=WAH,2=DST,4=AMP,5=NR,6=CAB,7=EQ,8=MOD,9=DLY,10=RVB,11=VOL,13=OTHER`)
/// - `0x07`: `param_count` (`u8`, `0..=8`)
/// - `0x08..0x0C`: `flags` (`u32 LE`: bit0=stereo, bit1=native ARM Thumb-2 PIC)
/// - `0x0C..0x10`: `code_len` (`u32 LE`, `0..=32_512`)
/// - `0x10..0x14`: `init_off` (`u32 LE`, byte offset inside code payload or `u32::MAX`)
/// - `0x14..0x18`: `reset_off` (`u32 LE`, byte offset inside code payload or `u32::MAX`)
/// - `0x18..0x1C`: `process_off` (`u32 LE`, byte offset inside code payload)
/// - `0x1C..0x20`: `state_bytes` (`u32 LE`, `0..=32_768`)
/// - `0x20..0x24`: `code_crc32` (`u32 LE`, IEEE CRC32 of `bytes[256..256 + code_len]`)
/// - `0x24..0x28`: `header_crc32` (`u32 LE`, IEEE CRC32 of `bytes[0..256]` with bytes `0x24..0x28` zeroed)
/// - `0x28..0x40`: `name` (`[u8; 24]`, ASCII zero-padded)
/// - `0x40..0x50`: `author` (`[u8; 16]`, ASCII zero-padded)
/// - `0x50..0x100`: `params[0..8]` (`8 * 22 = 176 B`)
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct UserFxHeader {
    pub abi_version: u16,
    pub category: u8,
    pub param_count: u8,
    pub flags: u32,
    pub code_len: u32,
    pub init_off: u32,
    pub reset_off: u32,
    pub process_off: u32,
    pub state_bytes: u32,
    pub code_crc32: u32,
    pub header_crc32: u32,
    pub name: [u8; 24],
    pub author: [u8; 16],
    pub params: [UserFxParamDesc; USER_FX_MAX_PARAMS],
}

impl UserFxHeader {
    pub const fn empty() -> Self {
        Self {
            abi_version: OGFX_ABI_VERSION,
            category: USER_FX_CAT_OTHER,
            param_count: 0,
            flags: 0,
            code_len: 0,
            init_off: u32::MAX,
            reset_off: u32::MAX,
            process_off: 0,
            state_bytes: 0,
            code_crc32: 0,
            header_crc32: 0,
            name: [0; 24],
            author: [0; 16],
            params: [UserFxParamDesc::empty(); USER_FX_MAX_PARAMS],
        }
    }

    pub fn name_str(&self) -> &str {
        let end = self.name.iter().position(|&b| b == 0).unwrap_or(24);
        core::str::from_utf8(&self.name[..end]).unwrap_or("Custom FX")
    }

    pub fn author_str(&self) -> &str {
        let end = self.author.iter().position(|&b| b == 0).unwrap_or(16);
        core::str::from_utf8(&self.author[..end]).unwrap_or("")
    }

    pub fn set_name(&mut self, s: &str) {
        self.name.fill(0);
        let b = s.as_bytes();
        let n = b.len().min(24);
        self.name[..n].copy_from_slice(&b[..n]);
    }

    pub fn set_author(&mut self, s: &str) {
        self.author.fill(0);
        let b = s.as_bytes();
        let n = b.len().min(16);
        self.author[..n].copy_from_slice(&b[..n]);
    }

    /// Encodes header into `out` and automatically computes and writes `header_crc32`.
    pub fn encode(&self, out: &mut [u8; USER_FX_HEADER_LEN]) {
        out.fill(0);
        out[0..4].copy_from_slice(&OGFX_MAGIC);
        out[4..6].copy_from_slice(&self.abi_version.to_le_bytes());
        out[6] = user_fx_cat_normalize(self.category);
        out[7] = self.param_count.min(USER_FX_MAX_PARAMS as u8);
        out[8..12].copy_from_slice(&self.flags.to_le_bytes());
        out[12..16].copy_from_slice(&self.code_len.to_le_bytes());
        out[16..20].copy_from_slice(&self.init_off.to_le_bytes());
        out[20..24].copy_from_slice(&self.reset_off.to_le_bytes());
        out[24..28].copy_from_slice(&self.process_off.to_le_bytes());
        out[28..32].copy_from_slice(&self.state_bytes.to_le_bytes());
        out[32..36].copy_from_slice(&self.code_crc32.to_le_bytes());
        // 0x24..0x28 left zeroed during CRC computation
        out[40..64].copy_from_slice(&self.name);
        out[64..80].copy_from_slice(&self.author);
        for i in 0..USER_FX_MAX_PARAMS {
            let off = 80 + i * UserFxParamDesc::WIRE_LEN;
            self.params[i].encode(&mut out[off..off + UserFxParamDesc::WIRE_LEN]);
        }
        let hcrc = crc32_ieee(out);
        out[36..40].copy_from_slice(&hcrc.to_le_bytes());
    }

    /// Decodes and CRC-verifies a 256-byte header slice.
    pub fn decode(bytes: &[u8]) -> Result<Self, &'static str> {
        if bytes.len() < USER_FX_HEADER_LEN {
            return Err("OGFX header truncated");
        }
        if bytes[0..4] != OGFX_MAGIC {
            return Err("Invalid OGFX magic");
        }
        let stored_crc = u32::from_le_bytes([bytes[36], bytes[37], bytes[38], bytes[39]]);
        let mut copy = [0u8; USER_FX_HEADER_LEN];
        copy.copy_from_slice(&bytes[..USER_FX_HEADER_LEN]);
        copy[36..40].fill(0);
        if crc32_ieee(&copy) != stored_crc {
            return Err("OGFX header CRC mismatch");
        }
        let abi_version = u16::from_le_bytes([bytes[4], bytes[5]]);
        if abi_version != OGFX_ABI_VERSION {
            return Err("Unsupported OGFX ABI version");
        }
        let category = user_fx_cat_normalize(bytes[6]);
        let param_count = bytes[7].min(USER_FX_MAX_PARAMS as u8);
        let flags = u32::from_le_bytes([bytes[8], bytes[9], bytes[10], bytes[11]]);
        let code_len = u32::from_le_bytes([bytes[12], bytes[13], bytes[14], bytes[15]]);
        let init_off = u32::from_le_bytes([bytes[16], bytes[17], bytes[18], bytes[19]]);
        let reset_off = u32::from_le_bytes([bytes[20], bytes[21], bytes[22], bytes[23]]);
        let process_off = u32::from_le_bytes([bytes[24], bytes[25], bytes[26], bytes[27]]);
        let state_bytes = u32::from_le_bytes([bytes[28], bytes[29], bytes[30], bytes[31]]);
        let code_crc32 = u32::from_le_bytes([bytes[32], bytes[33], bytes[34], bytes[35]]);
        if (code_len as usize) > USER_FX_MAX_CODE_LEN {
            return Err("OGFX code exceeds 32,512 B limit");
        }
        if (state_bytes as usize) > USER_FX_MAX_STATE_BYTES {
            return Err("OGFX state exceeds 32,768 B limit");
        }
        let mut name = [0u8; 24];
        name.copy_from_slice(&bytes[40..64]);
        let mut author = [0u8; 16];
        author.copy_from_slice(&bytes[64..80]);
        let mut params = [UserFxParamDesc::empty(); USER_FX_MAX_PARAMS];
        for i in 0..USER_FX_MAX_PARAMS {
            let off = 80 + i * UserFxParamDesc::WIRE_LEN;
            params[i] = UserFxParamDesc::decode(&bytes[off..off + UserFxParamDesc::WIRE_LEN])
                .ok_or("Invalid OGFX parameter descriptor")?;
        }
        Ok(Self {
            abi_version,
            category,
            param_count,
            flags,
            code_len,
            init_off,
            reset_off,
            process_off,
            state_bytes,
            code_crc32,
            header_crc32: stored_crc,
            name,
            author,
            params,
        })
    }

    /// Validates an entire `.ogfx` package (header CRC, bounds, entry offsets, and code CRC32).
    pub fn validate_package(pkg: &[u8]) -> Result<Self, &'static str> {
        let hdr = Self::decode(pkg)?;
        let need = USER_FX_HEADER_LEN + (hdr.code_len as usize);
        if pkg.len() < need {
            return Err("OGFX package shorter than declared code_len");
        }
        let code = &pkg[USER_FX_HEADER_LEN..need];
        if crc32_ieee(code) != hdr.code_crc32 {
            return Err("OGFX code CRC32 mismatch");
        }
        if (hdr.flags & OGFX_FLAG_NATIVE_ARM) != 0 {
            if hdr.code_len == 0 {
                return Err("Native ARM OGFX has empty code payload");
            }
            if hdr.process_off >= hdr.code_len {
                return Err("OGFX process_off out of bounds");
            }
            if hdr.init_off != u32::MAX && hdr.init_off >= hdr.code_len {
                return Err("OGFX init_off out of bounds");
            }
            if hdr.reset_off != u32::MAX && hdr.reset_off >= hdr.code_len {
                return Err("OGFX reset_off out of bounds");
            }
        }
        Ok(hdr)
    }

    /// Updates the classification byte inside a `.ogfx` package header and recomputes `header_crc32`.
    pub fn reclassify_package(buf: &mut [u8], new_cat: u8) -> bool {
        if buf.len() < USER_FX_HEADER_LEN || buf[0..4] != OGFX_MAGIC {
            return false;
        }
        buf[6] = user_fx_cat_normalize(new_cat);
        buf[36..40].fill(0);
        let hcrc = crc32_ieee(&buf[..USER_FX_HEADER_LEN]);
        buf[36..40].copy_from_slice(&hcrc.to_le_bytes());
        true
    }
}

/// Compact wire summary returned by `CMD_CUSTOM_USER_FX` subcommand `0` (`56 B` per slot).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UserFxSlotSummary {
    pub slot: u8,
    pub occupied: bool,
    pub category: u8,
    pub param_count: u8,
    pub flags: u32,
    pub code_len: u32,
    pub state_bytes: u32,
    pub name: [u8; 24],
    pub author: [u8; 16],
}

impl UserFxSlotSummary {
    pub const WIRE_LEN: usize = 56;

    pub const fn empty(slot: u8) -> Self {
        Self {
            slot,
            occupied: false,
            category: USER_FX_CAT_OTHER,
            param_count: 0,
            flags: 0,
            code_len: 0,
            state_bytes: 0,
            name: [0; 24],
            author: [0; 16],
        }
    }

    pub fn name_str(&self) -> &str {
        let end = self.name.iter().position(|&b| b == 0).unwrap_or(24);
        core::str::from_utf8(&self.name[..end]).unwrap_or("")
    }

    pub fn encode(&self, out: &mut [u8]) {
        if out.len() < Self::WIRE_LEN {
            return;
        }
        out[0] = self.slot;
        out[1] = u8::from(self.occupied);
        out[2] = self.category;
        out[3] = self.param_count;
        out[4..8].copy_from_slice(&self.flags.to_le_bytes());
        out[8..12].copy_from_slice(&self.code_len.to_le_bytes());
        out[12..16].copy_from_slice(&self.state_bytes.to_le_bytes());
        out[16..40].copy_from_slice(&self.name);
        out[40..56].copy_from_slice(&self.author);
    }

    pub fn decode(bytes: &[u8]) -> Option<Self> {
        if bytes.len() < Self::WIRE_LEN {
            return None;
        }
        let mut name = [0u8; 24];
        name.copy_from_slice(&bytes[16..40]);
        let mut author = [0u8; 16];
        author.copy_from_slice(&bytes[40..56]);
        Some(Self {
            slot: bytes[0],
            occupied: bytes[1] != 0,
            category: user_fx_cat_normalize(bytes[2]),
            param_count: bytes[3].min(USER_FX_MAX_PARAMS as u8),
            flags: u32::from_le_bytes([bytes[4], bytes[5], bytes[6], bytes[7]]),
            code_len: u32::from_le_bytes([bytes[8], bytes[9], bytes[10], bytes[11]]),
            state_bytes: u32::from_le_bytes([bytes[12], bytes[13], bytes[14], bytes[15]]),
            name,
            author,
        })
    }
}

/// C-ABI host math table passed into every `.ogfx` plugin callback.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct OgfxHostApi {
    pub api_version: u32,
    pub sample_rate: f32,
    pub block_size: u32,
    pub sinf_fn: extern "C" fn(f32) -> f32,
    pub cosf_fn: extern "C" fn(f32) -> f32,
    pub tanhf_fn: extern "C" fn(f32) -> f32,
    pub expf_fn: extern "C" fn(f32) -> f32,
    pub logf_fn: extern "C" fn(f32) -> f32,
    pub powf_fn: extern "C" fn(f32, f32) -> f32,
    pub sqrtf_fn: extern "C" fn(f32) -> f32,
    pub fabsf_fn: extern "C" fn(f32) -> f32,
}

/// C-ABI per-block processing context passed to `ogfx_process`.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct OgfxContext {
    pub sample_rate: f32,
    pub block_size: u32,
    pub route: u8,
    pub _pad: [u8; 3],
    pub tempo_bpm: f32,
}

pub type OgfxInitFn = unsafe extern "C" fn(state: *mut u8, state_bytes: u32, host: *const OgfxHostApi);
pub type OgfxResetFn = unsafe extern "C" fn(state: *mut u8, state_bytes: u32);
pub type OgfxProcessFn = unsafe extern "C" fn(
    state: *mut u8,
    left: *mut f32,
    right: *mut f32,
    n: u32,
    params: *const f32,
    ctx: *const OgfxContext,
    host: *const OgfxHostApi,
);

extern "C" fn host_sinf(x: f32) -> f32 { libm_sinf(x) }
extern "C" fn host_cosf(x: f32) -> f32 { libm_cosf(x) }
extern "C" fn host_tanhf(x: f32) -> f32 { crate::dsp::fast_tanh(x) }
extern "C" fn host_expf(x: f32) -> f32 { libm_expf(x) }
extern "C" fn host_logf(x: f32) -> f32 { libm_logf(x) }
extern "C" fn host_powf(x: f32, y: f32) -> f32 {
    if x <= 0.0 || !x.is_finite() || !y.is_finite() { 0.0 } else { libm_expf(y * libm_logf(x)) }
}
extern "C" fn host_sqrtf(x: f32) -> f32 {
    if x <= 0.0 || !x.is_finite() { 0.0 } else { crate::dsp::sqrt_f32(x) }
}
extern "C" fn host_fabsf(x: f32) -> f32 { x.abs() }

#[inline]
fn libm_sinf(x: f32) -> f32 {
    let y = x - ((x * core::f32::consts::FRAC_1_PI * 0.5 + 0.5) as i32 as f32) * core::f32::consts::TAU;
    let y2 = y * y;
    let p = y * (1.0 + y2 * (-0.16666667 + y2 * (0.008333334 + y2 * -0.0001984127)));
    if p.is_finite() { p.clamp(-1.0, 1.0) } else { 0.0 }
}

#[inline]
fn libm_cosf(x: f32) -> f32 {
    libm_sinf(x + core::f32::consts::FRAC_PI_2)
}

#[inline]
fn libm_expf(x: f32) -> f32 {
    let xc = x.clamp(-20.0, 20.0);
    // 2^(xc * log2(e)) via split integer + minimax polynomial
    let t = xc * core::f32::consts::LOG2_E;
    let k = if t >= 0.0 { t as i32 } else { (t as i32) - 1 };
    let f = t - k as f32;
    let p = 1.0
        + f * (core::f32::consts::LN_2
            + f * (0.2402265 + f * (0.0555041 + f * 0.0096181)));
    let bits = ((k + 127).clamp(1, 254) as u32) << 23;
    p * f32::from_bits(bits)
}

#[inline]
fn libm_logf(x: f32) -> f32 {
    if x <= 0.0 || !x.is_finite() {
        return -20.0;
    }
    let bits = x.to_bits();
    let exp = ((bits >> 23) as i32) - 127;
    let m = f32::from_bits((bits & 0x007F_FFFF) | 0x3F80_0000);
    let y = (m - 1.0) / (m + 1.0);
    let y2 = y * y;
    let ln_m = 2.0 * y * (1.0 + y2 * (0.33333334 + y2 * (0.2 + y2 * 0.14285715)));
    ln_m + (exp as f32) * core::f32::consts::LN_2
}

/// Builds the host C-ABI math table for the given sample rate and block size.
pub fn build_host_api(sample_rate: f32, block_size: u32) -> OgfxHostApi {
    OgfxHostApi {
        api_version: OGFX_ABI_VERSION as u32,
        sample_rate,
        block_size,
        sinf_fn: host_sinf,
        cosf_fn: host_cosf,
        tanhf_fn: host_tanhf,
        expf_fn: host_expf,
        logf_fn: host_logf,
        powf_fn: host_powf,
        sqrtf_fn: host_sqrtf,
        fabsf_fn: host_fabsf,
    }
}

/// Single runtime slot stored strictly in external SEMC SDRAM (`.sdram_bss`).
/// Size = `~64.3 KiB` (`8` slots = `~514 KiB` in `.sdram_bss`, `0 B` in DTCM/OCRAM).
#[repr(C, align(32))]
pub struct UserFxRuntimeSlot {
    pub occupied: bool,
    pub faulted: bool,
    pub slow_streak: u8,
    _pad: u8,
    pub pkg_len: u32,
    pub header: UserFxHeader,
    pub code: [u8; USER_FX_MAX_BYTES],
    pub state: [u8; USER_FX_MAX_STATE_BYTES],
}

impl UserFxRuntimeSlot {
    pub const fn zeroed() -> Self {
        Self {
            occupied: false,
            faulted: false,
            slow_streak: 0,
            _pad: 0,
            pkg_len: 0,
            header: UserFxHeader::empty(),
            code: [0; USER_FX_MAX_BYTES],
            state: [0; USER_FX_MAX_STATE_BYTES],
        }
    }

    pub fn clear(&mut self) {
        self.occupied = false;
        self.faulted = false;
        self.slow_streak = 0;
        self.pkg_len = 0;
        self.header = UserFxHeader::empty();
        self.code[..USER_FX_HEADER_LEN].fill(0);
        self.state.fill(0);
    }

    pub fn summary(&self, slot: u8) -> UserFxSlotSummary {
        if !self.occupied {
            return UserFxSlotSummary::empty(slot);
        }
        let mut flags = self.header.flags & !OGFX_STATUS_FLAG_FAULTED;
        if self.faulted {
            flags |= OGFX_STATUS_FLAG_FAULTED;
        }
        UserFxSlotSummary {
            slot,
            occupied: true,
            category: self.header.category,
            param_count: self.header.param_count,
            flags,
            code_len: self.header.code_len,
            state_bytes: self.header.state_bytes,
            name: self.header.name,
            author: self.header.author,
        }
    }
}

/// Complete 8-slot runtime bank (`~514 KiB` in `.sdram_bss` on firmware, heap-boxed on host).
#[repr(C, align(32))]
pub struct UserFxBank {
    pub slots: [UserFxRuntimeSlot; USER_FX_SLOTS],
}

impl UserFxBank {
    pub const fn zeroed() -> Self {
        Self {
            slots: [
                UserFxRuntimeSlot::zeroed(),
                UserFxRuntimeSlot::zeroed(),
                UserFxRuntimeSlot::zeroed(),
                UserFxRuntimeSlot::zeroed(),
                UserFxRuntimeSlot::zeroed(),
                UserFxRuntimeSlot::zeroed(),
                UserFxRuntimeSlot::zeroed(),
                UserFxRuntimeSlot::zeroed(),
            ],
        }
    }

    pub fn clear_all(&mut self) {
        for s in self.slots.iter_mut() {
            s.clear();
        }
    }

    pub fn clear_slot(&mut self, slot: usize) {
        if let Some(s) = self.slots.get_mut(slot) {
            s.clear();
        }
    }

    /// Validates, loads, cache-flushes (on ARM), and initializes a `.ogfx` plugin in `slot`.
    pub fn load_package(
        &mut self,
        slot: usize,
        pkg: &[u8],
        cache_flush_cb: Option<unsafe fn(usize, usize)>,
        sample_rate: f32,
    ) -> Result<UserFxHeader, &'static str> {
        if slot >= USER_FX_SLOTS {
            return Err("User FX slot out of range (0..7)");
        }
        if pkg.len() > USER_FX_MAX_BYTES {
            return Err("OGFX package exceeds 32 KiB limit");
        }
        let hdr = UserFxHeader::validate_package(pkg)?;
        let need = USER_FX_HEADER_LEN + hdr.code_len as usize;
        let rt = &mut self.slots[slot];
        rt.occupied = false;
        rt.faulted = false;
        rt.slow_streak = 0;
        rt.code[..need].copy_from_slice(&pkg[..need]);
        if need < USER_FX_MAX_BYTES {
            rt.code[need..].fill(0);
        }
        rt.state.fill(0);
        rt.header = hdr;
        rt.pkg_len = need as u32;

        #[cfg(all(target_os = "none", target_arch = "arm"))]
        {
            if let Some(flush) = cache_flush_cb {
                unsafe { flush(rt.code.as_ptr() as usize, USER_FX_MAX_BYTES) };
            }
            if (hdr.flags & OGFX_FLAG_NATIVE_ARM) != 0 && hdr.init_off != u32::MAX {
                let entry = (rt.code.as_ptr() as usize + USER_FX_HEADER_LEN + hdr.init_off as usize) | 1;
                let init_fn: OgfxInitFn = unsafe { core::mem::transmute(entry) };
                let host = build_host_api(sample_rate, 64);
                let st_len = (hdr.state_bytes as usize).min(USER_FX_MAX_STATE_BYTES) as u32;
                unsafe { init_fn(rt.state.as_mut_ptr(), st_len, &host) };
            }
        }
        #[cfg(not(all(target_os = "none", target_arch = "arm")))]
        let _ = (cache_flush_cb, sample_rate);

        rt.occupied = true;
        Ok(hdr)
    }

    /// Updates a loaded slot's category classification in RAM and recomputes its `.ogfx` header CRC32.
    pub fn reclassify(&mut self, slot: usize, new_cat: u8) -> bool {
        let Some(rt) = self.slots.get_mut(slot) else {
            return false;
        };
        if !rt.occupied {
            return false;
        }
        let norm = user_fx_cat_normalize(new_cat);
        if !UserFxHeader::reclassify_package(&mut rt.code[..USER_FX_HEADER_LEN], norm) {
            return false;
        }
        rt.header.category = norm;
        rt.header.header_crc32 =
            u32::from_le_bytes([rt.code[36], rt.code[37], rt.code[38], rt.code[39]]);
        true
    }

    /// Calls `ogfx_reset` (or clears fallback state) for the given slot.
    pub fn reset_slot(&mut self, slot: usize) {
        let Some(rt) = self.slots.get_mut(slot) else {
            return;
        };
        if !rt.occupied {
            return;
        }
        rt.state.fill(0);
        #[cfg(all(target_os = "none", target_arch = "arm"))]
        {
            if (rt.header.flags & OGFX_FLAG_NATIVE_ARM) != 0
                && rt.header.reset_off != u32::MAX
                && !rt.faulted
            {
                let entry = (rt.code.as_ptr() as usize
                    + USER_FX_HEADER_LEN
                    + rt.header.reset_off as usize)
                    | 1;
                let reset_fn: OgfxResetFn = unsafe { core::mem::transmute(entry) };
                let st_len = (rt.header.state_bytes as usize).min(USER_FX_MAX_STATE_BYTES) as u32;
                unsafe { reset_fn(rt.state.as_mut_ptr(), st_len) };
            }
        }
    }

    /// Runs one audio block through the plugin with DWT cycle watchdog and output NaN/Inf clamping.
    #[allow(clippy::too_many_arguments)]
    pub fn process_slot(
        &mut self,
        slot: usize,
        left: &mut [f32],
        right: &mut [f32],
        params: &[f32; MAX_SLOT_PARAMS],
        route: u8,
        sample_rate: f32,
        tempo_bpm: f32,
        dwt_cyc: impl Fn() -> u32,
    ) {
        let Some(rt) = self.slots.get_mut(slot) else {
            return;
        };
        if !rt.occupied || rt.faulted {
            return;
        }
        let n = left.len().min(right.len());
        if n == 0 {
            return;
        }
        let mut p8 = [0.0f32; USER_FX_MAX_PARAMS];
        p8.copy_from_slice(&params[..USER_FX_MAX_PARAMS]);

        #[cfg(all(target_os = "none", target_arch = "arm"))]
        let ran_native = if (rt.header.flags & OGFX_FLAG_NATIVE_ARM) != 0 {
            let entry =
                (rt.code.as_ptr() as usize + USER_FX_HEADER_LEN + rt.header.process_off as usize)
                    | 1;
            let proc_fn: OgfxProcessFn = unsafe { core::mem::transmute(entry) };
            let ctx = OgfxContext {
                sample_rate,
                block_size: n as u32,
                route,
                _pad: [0; 3],
                tempo_bpm,
            };
            let host = build_host_api(sample_rate, n as u32);
            let t0 = dwt_cyc();
            unsafe {
                proc_fn(
                    rt.state.as_mut_ptr(),
                    left.as_mut_ptr(),
                    right.as_mut_ptr(),
                    n as u32,
                    p8.as_ptr(),
                    &ctx,
                    &host,
                );
            }
            let dt = dwt_cyc().wrapping_sub(t0);
            if dt > 550_000 {
                rt.slow_streak = rt.slow_streak.saturating_add(1);
                if rt.slow_streak >= 3 {
                    rt.faulted = true;
                }
            } else {
                rt.slow_streak = 0;
            }
            true
        } else {
            false
        };

        #[cfg(not(all(target_os = "none", target_arch = "arm")))]
        let ran_native = {
            let _ = (&dwt_cyc, route, tempo_bpm);
            false
        };

        if !ran_native {
            run_fallback_dsp(rt, left, right, n, &p8, sample_rate);
        }

        // Strict output sanitization: prevent NaN/Inf or runaway gain from corrupting downstream blocks.
        for i in 0..n {
            let sl = left[i];
            let sr = right[i];
            left[i] = if sl.is_finite() { sl.clamp(-16.0, 16.0) } else { 0.0 };
            right[i] = if sr.is_finite() { sr.clamp(-16.0, 16.0) } else { 0.0 };
        }
    }
}

/// Safe deterministic category-aware fallback DSP used by the host Virtual engine, tests,
/// and stub `.ogfx` packages that do not set `OGFX_FLAG_NATIVE_ARM`.
fn run_fallback_dsp(
    rt: &mut UserFxRuntimeSlot,
    left: &mut [f32],
    right: &mut [f32],
    n: usize,
    params: &[f32; USER_FX_MAX_PARAMS],
    sample_rate: f32,
) {
    let norm = |idx: usize, def: f32| -> f32 {
        let pd = &rt.header.params[idx];
        let span = pd.max - pd.min;
        if span <= 1e-6 || !params[idx].is_finite() {
            def
        } else {
            ((params[idx] - pd.min) / span).clamp(0.0, 1.0)
        }
    };
    let sr = sample_rate.max(44_100.0);
    match user_fx_cat_normalize(rt.header.category) {
        USER_FX_CAT_DST | USER_FX_CAT_AMP => {
            let drive = 1.0 + norm(0, 0.5) * 14.0;
            let level = norm(4, norm(1, 0.5)) * 1.4;
            for i in 0..n {
                left[i] = crate::dsp::fast_tanh(left[i] * drive) * level;
                right[i] = crate::dsp::fast_tanh(right[i] * drive) * level;
            }
        }
        USER_FX_CAT_MOD => {
            let rate_hz = 0.2 + norm(0, 0.4) * 9.8;
            let depth = norm(1, 0.6);
            let mut phase = f32::from_le_bytes([rt.state[0], rt.state[1], rt.state[2], rt.state[3]]);
            if !phase.is_finite() {
                phase = 0.0;
            }
            let inc = core::f32::consts::TAU * rate_hz / sr;
            for i in 0..n {
                let lfo_l = 0.5 + 0.5 * libm_sinf(phase);
                let lfo_r = 0.5 + 0.5 * libm_sinf(phase + core::f32::consts::FRAC_PI_2);
                left[i] *= 1.0 - depth * (1.0 - lfo_l);
                right[i] *= 1.0 - depth * (1.0 - lfo_r);
                phase += inc;
                if phase >= core::f32::consts::TAU {
                    phase -= core::f32::consts::TAU;
                }
            }
            rt.state[0..4].copy_from_slice(&phase.to_le_bytes());
        }
        USER_FX_CAT_DLY | USER_FX_CAT_RVB => {
            let mix = norm(0, 0.35);
            let fb = norm(1, 0.35) * 0.7;
            let mut wp = u32::from_le_bytes([rt.state[0], rt.state[1], rt.state[2], rt.state[3]]) as usize;
            const RING_SAMPLES: usize = 4096;
            if wp >= RING_SAMPLES {
                wp = 0;
            }
            let buf_bytes = &mut rt.state[16..16 + RING_SAMPLES * 4];
            for i in 0..n {
                let off = wp * 4;
                let delayed = f32::from_le_bytes([
                    buf_bytes[off],
                    buf_bytes[off + 1],
                    buf_bytes[off + 2],
                    buf_bytes[off + 3],
                ]);
                let d_clean = if delayed.is_finite() { delayed } else { 0.0 };
                let x = 0.5 * (left[i] + right[i]);
                let w = (x + d_clean * fb).clamp(-4.0, 4.0);
                buf_bytes[off..off + 4].copy_from_slice(&w.to_le_bytes());
                left[i] = left[i] * (1.0 - mix * 0.5) + d_clean * mix;
                right[i] = right[i] * (1.0 - mix * 0.5) + d_clean * mix;
                wp = (wp + 1) % RING_SAMPLES;
            }
            rt.state[0..4].copy_from_slice(&(wp as u32).to_le_bytes());
        }
        _ => {
            let gain = norm(0, 0.5) * 2.0;
            for i in 0..n {
                left[i] *= gain;
                right[i] *= gain;
            }
        }
    }
}
