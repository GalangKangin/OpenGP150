// SPDX-License-Identifier: GPL-3.0-only
// OpenGP150 portable preset bundle & compact `OGP1:` share-code codec (CRC32 + base64url).

use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec::Vec;

use crate::{
    PRESET_LEN, PresetControlMap, PresetScenes, crc32_ieee, effect_category_from_id,
    is_effect_empty, midi::PresetMidiConfig,
};

pub const OGP_SHARE_PREFIX: &str = "OGP1:";
pub const OGP_BUNDLE_VERSION: u8 = 1;

/// Complete self-contained preset snapshot used for `.ogp` bundles and `OGP1:` share codes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OgpSharePayload {
    pub version: u8,
    pub preset: [u8; PRESET_LEN],
    pub ctrl_map: PresetControlMap,
    pub midi_cfg: PresetMidiConfig,
    pub scenes: PresetScenes,
    pub scene_led_colors: [u8; 4],
}

impl OgpSharePayload {
    pub fn preset_name(&self) -> String {
        let end = self.preset[0x2C..0x3C]
            .iter()
            .position(|&b| b == 0)
            .unwrap_or(16);
        String::from_utf8_lossy(&self.preset[0x2C..0x2C + end])
            .trim()
            .to_string()
    }

    /// Scans the 12-slot preset chain for required user NAM and Cab IR slot indices (1-based).
    pub fn required_assets(&self) -> (Vec<u8>, Vec<u8>) {
        let mut nam_slots = Vec::new();
        let mut ir_slots = Vec::new();
        for slot in 0..crate::BLOCK_COUNT {
            let base = 0x84 + slot * 0x44;
            let eff_id = u32::from_le_bytes([
                self.preset[base + 4],
                self.preset[base + 5],
                self.preset[base + 6],
                self.preset[base + 7],
            ]);
            if is_effect_empty(eff_id) {
                continue;
            }
            let cat = effect_category_from_id(eff_id, slot);
            if cat == 3 {
                // NAM slot index is param[6] (1-based slot index; 0 = none)
                let p_off = crate::preset_param_offset(slot, 6);
                let val = f32::from_le_bytes([
                    self.preset[p_off],
                    self.preset[p_off + 1],
                    self.preset[p_off + 2],
                    self.preset[p_off + 3],
                ]);
                let idx = if val.is_finite() { (val + 0.5) as i32 } else { 0 };
                if idx > 0 && idx <= crate::NAM_BANK as i32 && !nam_slots.contains(&(idx as u8)) {
                    nam_slots.push(idx as u8);
                }
            } else if cat == 6 {
                // User IR slot index is CAB_IR_SLOT_PARAM_IDX (3) when >= 1 (0 = whitebox cab)
                let p_off = crate::preset_param_offset(slot, crate::CAB_IR_SLOT_PARAM_IDX);
                let val = f32::from_le_bytes([
                    self.preset[p_off],
                    self.preset[p_off + 1],
                    self.preset[p_off + 2],
                    self.preset[p_off + 3],
                ]);
                let idx = if val.is_finite() { (val + 0.5) as i32 } else { 0 };
                if idx > 0 && idx <= crate::CAB_IR_BANK as i32 && !ir_slots.contains(&(idx as u8)) {
                    ir_slots.push(idx as u8);
                }
            }
        }
        (nam_slots, ir_slots)
    }

    /// Returns human-readable missing asset warnings given occupied NAM/IR slot flags (1-based).
    pub fn check_missing_assets(&self, nam_occupied: &[bool], ir_occupied: &[bool]) -> Vec<String> {
        let (nams, irs) = self.required_assets();
        let mut missing = Vec::new();
        for s in nams {
            let idx = (s as usize).saturating_sub(1);
            if !nam_occupied.get(idx).copied().unwrap_or(false) {
                missing.push(format!("NAM Slot {s} is empty (load in Vault)"));
            }
        }
        for s in irs {
            let idx = (s as usize).saturating_sub(1);
            if !ir_occupied.get(idx).copied().unwrap_or(false) {
                missing.push(format!("Cab IR Slot {s} is empty (load in Vault)"));
            }
        }
        missing
    }

    pub fn to_bytes(&self) -> Vec<u8> {
        let mut ctrl = [0u8; PresetControlMap::WIRE_LEN];
        self.ctrl_map.encode(&mut ctrl);
        let mut midi = [0u8; PresetMidiConfig::WIRE_LEN];
        self.midi_cfg.encode(&mut midi);
        let mut sc = [0u8; crate::PRESET_SCENES_WIRE_LEN];
        self.scenes.encode(&mut sc);

        let mut raw = Vec::with_capacity(1 + 4 + PRESET_LEN + ctrl.len() + midi.len() + sc.len() + 4);
        raw.push(self.version);
        raw.extend_from_slice(&self.scene_led_colors);
        raw.extend_from_slice(&self.preset);
        raw.extend_from_slice(&ctrl);
        raw.extend_from_slice(&midi);
        raw.extend_from_slice(&sc);
        let crc = crc32_ieee(&raw);
        raw.extend_from_slice(&crc.to_le_bytes());
        raw
    }

    pub fn from_bytes(raw: &[u8]) -> Result<Self, &'static str> {
        let expected_len = 1
            + 4
            + PRESET_LEN
            + PresetControlMap::WIRE_LEN
            + PresetMidiConfig::WIRE_LEN
            + crate::PRESET_SCENES_WIRE_LEN
            + 4;
        if raw.len() != expected_len {
            return Err("Invalid OGP payload length");
        }
        let body = &raw[..raw.len() - 4];
        let stored_crc = u32::from_le_bytes([
            raw[raw.len() - 4],
            raw[raw.len() - 3],
            raw[raw.len() - 2],
            raw[raw.len() - 1],
        ]);
        if crc32_ieee(body) != stored_crc {
            return Err("OGP CRC32 mismatch");
        }
        let version = body[0];
        if version != OGP_BUNDLE_VERSION {
            return Err("Unsupported OGP version");
        }
        let mut off = 1;
        let scene_led_colors = [
            body[off].min(crate::FS_LED_MAX),
            body[off + 1].min(crate::FS_LED_MAX),
            body[off + 2].min(crate::FS_LED_MAX),
            body[off + 3].min(crate::FS_LED_MAX),
        ];
        off += 4;
        let mut preset = [0u8; PRESET_LEN];
        preset.copy_from_slice(&body[off..off + PRESET_LEN]);
        off += PRESET_LEN;
        let ctrl_map = PresetControlMap::decode(&body[off..off + PresetControlMap::WIRE_LEN])
            .ok_or("Invalid EXP/CTRL map")?;
        off += PresetControlMap::WIRE_LEN;
        let midi_cfg = PresetMidiConfig::decode(&body[off..off + PresetMidiConfig::WIRE_LEN])
            .ok_or("Invalid MIDI/Stomp config")?;
        off += PresetMidiConfig::WIRE_LEN;
        let scenes = PresetScenes::decode(&body[off..off + crate::PRESET_SCENES_WIRE_LEN])
            .ok_or("Invalid Scenes data")?;
        Ok(Self {
            version,
            preset,
            ctrl_map,
            midi_cfg,
            scenes,
            scene_led_colors,
        })
    }

    pub fn encode_share_code(&self) -> String {
        let mut out = String::from(OGP_SHARE_PREFIX);
        out.push_str(&base64url_encode(&self.to_bytes()));
        out
    }

    pub fn decode_share_code(code: &str) -> Result<Self, &'static str> {
        let trimmed = code.trim();
        let b64 = trimmed
            .strip_prefix(OGP_SHARE_PREFIX)
            .ok_or("Share code must start with OGP1:")?;
        let bytes = base64url_decode(b64).ok_or("Invalid base64url share code")?;
        Self::from_bytes(&bytes)
    }
}

/// URL-safe base64 encoder without `=` padding (RFC 4648 Section 5).
pub fn base64url_encode(input: &[u8]) -> String {
    const LUT: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
    let mut out = String::with_capacity((input.len() * 4).div_ceil(3));
    let mut i = 0;
    while i < input.len() {
        let b0 = input[i] as u32;
        let b1 = if i + 1 < input.len() { input[i + 1] as u32 } else { 0 };
        let b2 = if i + 2 < input.len() { input[i + 2] as u32 } else { 0 };
        let n = (b0 << 16) | (b1 << 8) | b2;
        out.push(LUT[((n >> 18) & 0x3F) as usize] as char);
        out.push(LUT[((n >> 12) & 0x3F) as usize] as char);
        if i + 1 < input.len() {
            out.push(LUT[((n >> 6) & 0x3F) as usize] as char);
        }
        if i + 2 < input.len() {
            out.push(LUT[(n & 0x3F) as usize] as char);
        }
        i += 3;
    }
    out
}

/// URL-safe base64 decoder (tolerates optional `=` padding and ASCII whitespace).
pub fn base64url_decode(input: &str) -> Option<Vec<u8>> {
    fn val(b: u8) -> Option<u32> {
        match b {
            b'A'..=b'Z' => Some((b - b'A') as u32),
            b'a'..=b'z' => Some((b - b'a' + 26) as u32),
            b'0'..=b'9' => Some((b - b'0' + 52) as u32),
            b'-' | b'+' => Some(62),
            b'_' | b'/' => Some(63),
            _ => None,
        }
    }
    let clean: Vec<u8> = input
        .bytes()
        .filter(|b| !b.is_ascii_whitespace() && *b != b'=')
        .collect();
    if clean.len() % 4 == 1 {
        return None;
    }
    let mut out = Vec::with_capacity((clean.len() * 3) / 4);
    let mut i = 0;
    while i < clean.len() {
        let v0 = val(clean[i])?;
        let v1 = val(*clean.get(i + 1)?)?;
        out.push(((v0 << 2) | (v1 >> 4)) as u8);
        if let Some(&c2) = clean.get(i + 2) {
            let v2 = val(c2)?;
            out.push((((v1 & 0x0F) << 4) | (v2 >> 2)) as u8);
            if let Some(&c3) = clean.get(i + 3) {
                let v3 = val(c3)?;
                out.push((((v2 & 0x03) << 6) | v3) as u8);
            }
        }
        i += 4;
    }
    Some(out)
}
